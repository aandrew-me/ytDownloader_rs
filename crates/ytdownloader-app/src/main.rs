#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub(crate) const APP_DISPLAY_NAME: &str = "YTDownloader RS";

mod about_view;
mod app_state;
mod assets;
mod browser_media;
mod browser_session;
mod browser_view;
mod compressor_view;
mod history_view;
mod home;
mod hotkey;
mod http_img;
mod instance_activation;
mod logs_view;
mod mode_toggle;
mod notifications;
mod paste_button;
mod playlist_view;
mod prefs_view;
mod progress_bar;
mod search_view;
mod select_choice;
mod sidebar;
mod smooth_scroll;
mod subscriptions;
mod subscriptions_view;
mod taskbar_progress;
mod themes;
mod thumbnail_cache;
mod tray;
mod updater;
mod worker_progress;
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
mod wayland;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use about_view::AboutView;
use app_state::{AppState, AppStateEvent, h_flex_dir};
use assets::{AppAssets, AppIcon, register_app_fonts};
use gpui_kit::base::{Button as BaseButton, LayoutDirection, LogicalStyledExt as _};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, Size, StyledExt as _, Theme, WindowExt as _,
    h_flex, v_flex,
};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, AppContext as _, Bounds, Context, Div, ElementId,
    Entity, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, TaskExt as _,
    TestSupportExt as _, TitlebarOptions, Window, WindowBounds, WindowOptions, div, img, point,
    prelude::FluentBuilder as _, px, size,
};
use ytdownloader_core::binaries::{
    auto_update_ytdlp, download_ytdlp_for_channel_with_proxy,
    find_system_yt_dlp, validated_ytdlp_version, ytdlp_is_managed,
};
use ytdownloader_core::config::{acquire_single_instance_lock, user_data_dir};
use ytdownloader_core::history::DownloadHistory;
use ytdownloader_core::logs::LogLevel;
use ytdownloader_core::ytdlp::CancelHandle;
use browser_view::{BrowserEvent, BrowserView};
use compressor_view::CompressorView;
use history_view::HistoryView;
use home::{HomeEvent, HomeView};
use hotkey::HotkeyController;
use logs_view::LogsView;
use playlist_view::PlaylistView;
use prefs_view::PrefsView;
use search_view::{SearchEvent, SearchView};
use select_choice::{ChoiceItem, make_select, sync_theme_select, theme_choices};
use sidebar::app_sidebar;
use themes::{
    AVAILABLE_THEMES, ThemePalette, apply_theme, apply_zoom, sidebar_background, window_background,
};
use tray::{CloseBehavior, NativeWindow, TrayAction, TrayController, TrayLabels};

const PAGE_SLIDE_DURATION: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavPage {
    Home,
    Search,
    Browser,
    Playlist,
    Subscriptions,
    Compressor,
    History,
    Preferences,
    Logs,
    About,
}

struct MainShell {
    state: Entity<AppState>,
    active_page: NavPage,
    nav_anim_epoch: u64,
    home: Entity<HomeView>,
    search_view: Option<Entity<SearchView>>,
    browser_view: Option<Entity<BrowserView>>,
    playlist_view: Option<Entity<PlaylistView>>,
    compressor_view: Option<Entity<CompressorView>>,
    history_view: Option<Entity<HistoryView>>,
    subscriptions_view: Option<Entity<subscriptions_view::SubscriptionsView>>,
    logs_view: Option<Entity<LogsView>>,
    prefs_view: Option<Entity<PrefsView>>,
    about_view: Option<Entity<AboutView>>,
    theme_select: Entity<SelectState<Vec<ChoiceItem>>>,
    system_ytdlp: Option<PathBuf>,
    _pending_ytdlp_auto_update: Option<Task<()>>,
    taskbar_progress: taskbar_progress::TaskbarProgress,
    subscriptions: Vec<Subscription>,
}

enum StartupDlEvent {
    Progress(f32),
    Finished(
        Result<PathBuf, String>,
        Option<PathBuf>,
        app_state::YtDlpUpdatePermit,
    ),
}

impl MainShell {
    fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Entity<SearchView> {
        self.search_view.get_or_insert_with(|| {
            let view = cx.new(|cx| SearchView::new(self.state.clone(), window, cx));
            let subscription = cx.subscribe_in(&view, window, |this, _, ev: &SearchEvent, window, cx| {
                let SearchEvent::OpenVideoUrl(url) = ev;
                this.home.update(cx, |h, cx| h.open_video_url(url.clone(), window, cx));
                this.switch_page(NavPage::Home, window, cx);
            });
            self.subscriptions.push(subscription);
            self.subscriptions.push(cx.observe(&view, |this, _, cx| {
                this.try_close_after_downloads(cx);
            }));
            view
        })
    }

    fn browser(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Entity<BrowserView> {
        self.browser_view.get_or_insert_with(|| {
            let view = cx.new(|cx| BrowserView::new(self.state.clone(), window, cx));
            self.subscriptions.push(cx.subscribe_in(&view, window, |this, view, ev: &BrowserEvent, window, cx| {
                let (url, embedded_cookies) = match ev {
                    BrowserEvent::Media(item) => {
                        this.home.update(cx, |home, cx| home.enqueue_media(item, cx));
                        if item.job.playback.is_none() { this.switch_page(NavPage::Home, window, cx); }
                        return;
                    }
                    BrowserEvent::Download {url, embedded_cookies} => (url, embedded_cookies),
                };
                let accepted = this.home.update(cx, |home, cx| {
                    if let Some(grant) = embedded_cookies {
                        home.open_browser_session_url(url.clone(), grant, window, cx)
                    } else {
                        home.open_browser_url(url.clone(), window, cx)
                    }
                });
                if accepted {
                    this.switch_page(NavPage::Home, window, cx);
                } else {
                    view.update(cx, |browser, cx| browser.download_busy(cx));
                }
            }));
            view
        })
    }

    fn playlist(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Entity<PlaylistView> {
        self.playlist_view.get_or_insert_with(|| {
            let view = cx.new(|cx| PlaylistView::new(self.state.clone(), window, cx));
            let subscription = cx.observe_in(&view, window, |this, _, window, cx| {
                this.sync_taskbar_progress(window, cx);
                this.try_close_after_downloads(cx);
            });
            self.subscriptions.push(subscription);
            view
        })
    }

    fn compressor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Entity<CompressorView> {
        self.compressor_view.get_or_insert_with(|| {
            let view = cx.new(|cx| CompressorView::new(self.state.clone(), window, cx));
            self.subscriptions.push(cx.observe(&view, |this, _, cx| {
                this.try_close_after_downloads(cx);
            }));
            view
        })
    }

    fn has_active_work(&self, cx: &gpui_kit::App) -> bool {
        let home = self.home.read(cx);
        let state = self.state.read(cx);
        home.has_active_downloads() || home.is_fetching_info()
            || self.playlist_view.as_ref().is_some_and(|view| {
                let playlist = view.read(cx);
                playlist.has_active_downloads() || playlist.is_fetching_selective()
            })
            || self.compressor_view.as_ref()
                .is_some_and(|view| view.read(cx).has_active_compression())
            || self.search_view.as_ref().is_some_and(|view| view.read(cx).is_searching_now())
            || state.ytdlp_update.is_running()
            || state.feeds.busy()
            || state.ytdlp_download_progress.is_some()
            || matches!(state.app_update, updater::Status::Downloading(..))
    }

    fn try_close_after_downloads(&self, cx: &gpui_kit::App) {
        if self.home.read(cx).wants_close_after_downloads() && !self.has_active_work(cx) {
            cx.quit();
        }
    }

    fn preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) -> &Entity<PrefsView> {
        self.prefs_view
            .get_or_insert_with(|| cx.new(|cx| PrefsView::new(self.state.clone(), window, cx)))
    }

    fn sync_taskbar_progress(&mut self, window: &Window, cx: &gpui_kit::App) {
        let playlist = self
            .playlist_view
            .iter()
            .flat_map(|view| view.read(cx).active_download_percents());
        let progress = taskbar_progress::average_percent(
            self.home.read(cx).active_download_percents().chain(playlist),
        );
        self.taskbar_progress.update(window, progress);
    }

    fn switch_page(&mut self, page: NavPage, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_page != page {
            if self.active_page == NavPage::Browser && let Some(view) = &self.browser_view {
                view.update(cx, |browser, cx| browser.leave(cx));
            }
            thumbnail_cache::finish_page(cx);
            self.active_page = page;
            self.nav_anim_epoch = self.nav_anim_epoch.wrapping_add(1);
        }
        match page {
            NavPage::Home => self.home.update(cx, |h, cx| h.focus(window, cx)),
            NavPage::Browser => self.browser(window, cx).update(cx, |b, cx| b.enter(window, cx)),
            NavPage::Playlist => self.playlist(window, cx).update(cx, |p, cx| p.focus(window, cx)),
            _ => {}
        }
        cx.notify();
    }

    fn start_ytdlp_download(&mut self, cx: &mut Context<Self>) {
        // An invalid YTDOWNLOADER_YTDLP_PATH override is an error, never a download prompt.
        if self.state.read(cx).binaries.yt_dlp.is_none()
            && std::env::var_os("YTDOWNLOADER_YTDLP_PATH").is_some()
        {
            self.state.update(cx, |st, _| {
                st.ytdlp_download_error = Some(app_state::MISSING_YTDLP_OVERRIDE.into());
            });
            cx.notify();
            return;
        }
        let state = self.state.read(cx);
        let Some(permit) = state.ytdlp_update.try_begin() else {
            return;
        };
        let channel = state.config.ytdlp_channel.clone();
        let proxy = state.proxy_policy.clone();
        self.state.update(cx, |st, _| {
            st.ytdlp_download_progress = Some(0.0);
            st.ytdlp_download_error = None;
        });
        let (tx, rx) = async_channel::unbounded::<StartupDlEvent>();
        std::thread::spawn(move || {
            let result = download_ytdlp_for_channel_with_proxy(&channel, &proxy, |p| {
                let _ = tx.send_blocking(StartupDlEvent::Progress(p));
            });
            let system_fallback = if result.is_err() {
                find_system_yt_dlp()
            } else {
                None
            };
            let _ = tx.send_blocking(StartupDlEvent::Finished(result, system_fallback, permit));
        });
        let state_for_progress = self.state.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                let is_done = matches!(ev, StartupDlEvent::Finished(..));
                let _ = this.update(cx, |shell, cx| {
                    match ev {
                        StartupDlEvent::Progress(progress) => {
                            state_for_progress.update(cx, |st, _| {
                                st.ytdlp_download_progress = Some(progress);
                            });
                        }
                        StartupDlEvent::Finished(Ok(path), _, permit) => {
                            state_for_progress.update(cx, |st, _| {
                                if st.config.normalized_ytdlp_source() == "custom" {
                                    st.config.ytdlp_source = "bundled".into();
                                }
                                st.config.ytdlp_path = path.to_string_lossy().into_owned();
                                st.reload_binaries();
                                st.save();
                                st.ytdlp_download_progress = None;
                                st.ytdlp_download_error = None;
                                st.logs.push(
                                    LogLevel::Info,
                                    "binaries",
                                    format!("Downloaded yt-dlp to {}", path.display()),
                                );
                            });
                            state_for_progress.update(cx, |_, cx| permit.finish(cx));
                        }
                        StartupDlEvent::Finished(Err(error), sys_bin, permit) => {
                            shell.system_ytdlp = sys_bin;
                            state_for_progress.update(cx, |st, _| {
                                st.logs.push(
                                    LogLevel::Error,
                                    "binaries",
                                    format!("Automatic yt-dlp download failed: {error}"),
                                );
                                st.ytdlp_download_progress = None;
                                st.ytdlp_download_error = Some(error);
                            });
                            state_for_progress.update(cx, |_, cx| permit.finish(cx));
                        }
                    }
                    cx.notify();
                });
                if is_done {
                    break;
                }
            }
        })
        .detach();
    }

    fn start_ytdlp_auto_update(&mut self, cx: &mut Context<Self>) {
        // Replacing a pending check keeps the latest request. A subprocess that already
        // owns the update slot runs to completion before its replacement can start.
        self._pending_ytdlp_auto_update = Some(cx.spawn(async move |this, cx| {
            while let Ok(false) = this.update(cx, |shell, cx| shell.try_start_ytdlp_auto_update(cx)) {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
            }
        }));
    }

    fn try_start_ytdlp_auto_update(&self, cx: &mut Context<Self>) -> bool {
        let st = self.state.read(cx);
        if st.probing_binaries || st.ytdlp_update.is_running() || st.feeds.busy() {
            return false;
        }
        let Some(ytdlp_path) = st.binaries.yt_dlp.clone() else {
            return true;
        };
        let home = self.home.read(cx);
        let playlist_busy = self.playlist_view.as_ref().is_some_and(|view| {
            let playlist = view.read(cx);
            playlist.has_active_downloads() || playlist.is_fetching_selective()
        });
        let search_busy = self
            .search_view
            .as_ref()
            .is_some_and(|view| view.read(cx).is_searching_now());
        if home.has_active_downloads() || home.is_fetching_info() || playlist_busy || search_busy {
            return false;
        }

        let gate = st.ytdlp_update.clone();
        let Some(permit) = gate.try_begin() else {
            return false;
        };
        let state = self.state.clone();
        let binaries = st.binaries.clone();
        let channel = st.config.ytdlp_channel.clone();
        let env_override = std::env::var_os("YTDOWNLOADER_YTDLP_PATH").is_some();
        let is_managed = ytdlp_is_managed(&ytdlp_path, &st.config.ytdlp_source, env_override);
        state.update(cx, |_, cx| cx.notify());

        let progress_poll = cx.spawn(async move |this, cx| {
            while gate.is_running() && this.update(cx, |_, cx| cx.notify()).is_ok() {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
            }
        });

        cx.spawn(async move |_, cx| {
            let task = cx.background_executor().spawn(async move {
                let result = auto_update_ytdlp(&binaries, &channel, is_managed, |event| {
                    permit.report(event);
                });
                (result, permit)
            });
            let (result, permit) = task.await;
            drop(progress_poll);
            state.update(cx, |st, cx| {
                match result {
                    Ok(outcome) => {
                        let (level, status) = if outcome.skipped || outcome.succeeded {
                            (LogLevel::Info, "yt-dlp auto-update")
                        } else {
                            (LogLevel::Warn, "yt-dlp auto-update failed")
                        };
                        st.logs.push(level, "binaries", format!("{status}: {}", outcome.message));
                        if st.binaries.yt_dlp.as_ref() == Some(&ytdlp_path)
                            && let Some(version) = outcome.version
                        {
                            st.ytdlp_version = Some(version);
                        }
                    }
                    Err(error) => st.logs.push(
                        LogLevel::Warn,
                        "binaries",
                        format!("yt-dlp auto-update check failed: {error}"),
                    ),
                }
                permit.finish(cx);
            });
        })
        .detach();
        true
    }
    fn browse_ytdlp_fallback(&mut self, cx: &mut Context<Self>) {
        let prompt = self
            .state
            .read(cx)
            .translations
            .t_or("locateBinary", "Browse for yt-dlp...")
            .to_string();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        let state = self.state.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(file) = paths.into_iter().next() else {
                return;
            };
            let check_path = file.clone();
            let valid = cx
                .background_executor()
                .spawn(async move { validated_ytdlp_version(&check_path).is_some() })
                .await;
            let _ = this.update(cx, |shell, cx| {
                state.update(cx, |st, _| {
                    if valid {
                        st.config.ytdlp_source = "custom".into();
                        st.config.ytdlp_custom_path = file.to_string_lossy().into_owned();
                        st.config.ytdlp_path = file.to_string_lossy().into_owned();
                        st.reload_binaries();
                        st.save();
                        st.ytdlp_download_error = None;
                    } else {
                        let msg = st
                            .translations
                            .t_or(
                                "invalidBinarySelected",
                                "The selected file is not a valid yt-dlp binary. Please choose a valid yt-dlp executable.",
                            )
                            .to_string();
                        st.ytdlp_download_error = Some(msg);
                    }
                });
                if valid {
                    shell.start_ytdlp_auto_update(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn use_system_ytdlp_fallback(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.system_ytdlp.clone() else {
            return;
        };
        self.state.update(cx, |st, _| {
            st.config.ytdlp_source = "system".into();
            st.config.ytdlp_path = path.to_string_lossy().into_owned();
            st.reload_binaries();
            st.save();
            st.ytdlp_download_error = None;
        });
        self.start_ytdlp_auto_update(cx);
        cx.notify();
    }

    fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let home = cx.new(|cx| HomeView::new(state.clone(), window, cx));

        let current = state.read(cx).config.theme.clone();
        let theme_select = make_select(theme_choices(), &current, window, cx);

        let sub = cx.subscribe(
            &theme_select,
            |this, _, ev: &SelectEvent<Vec<ChoiceItem>>, cx| {
                if let SelectEvent::Confirm(Some(val)) = ev {
                    this.state.update(cx, |state, cx| state.set_theme(val, cx));
                    cx.notify();
                }
            },
        );

        let playlist_sub = cx.subscribe_in(&home, window, |this, _, ev: &HomeEvent, window, cx| {
            let HomeEvent::OpenPlaylist(url) = ev else {
                if let HomeEvent::DetectedMedia(page)=ev
                    && let Some(view)=this.browser_view.clone()
                    && view.read(cx).live_url(cx).as_ref()==Some(page)
                    && matches!(this.active_page,NavPage::Home|NavPage::Browser) {
                    this.switch_page(NavPage::Browser,window,cx);
                    view.update(cx,|v,cx|v.scan(window,cx));
                }
                return;
            };
            let url = url.clone();
            this.playlist(window, cx).update(cx, |p, cx| p.load_playlist_url(url, cx));
            this.switch_page(NavPage::Playlist, window, cx);
        });

        let update_sub = cx.observe(&state, |this, _, cx| {
            this.try_close_after_downloads(cx);
            cx.notify();
        });
        let ytdlp_source_sub = cx.subscribe(
            &state,
            |this, _, ev: &AppStateEvent, cx| match ev {
                AppStateEvent::YtDlpSourceChanged => this.start_ytdlp_auto_update(cx),
                AppStateEvent::YtDlpUpdateFinished => {
                    this.home.update(cx, |home, cx| home.on_ytdlp_update_finished(cx));
                }
                _ => {}
            },
        );
        let home_progress_sub = cx.observe_in(&home, window, |this, _, window, cx| {
            this.sync_taskbar_progress(window, cx);
            this.try_close_after_downloads(cx);
        });
        home.update(cx, |h, cx| h.focus(window, cx));

        Self {
            state,
            active_page: NavPage::Home,
            nav_anim_epoch: 0,
            home,
            search_view: None,
            browser_view: None,
            playlist_view: None,
            compressor_view: None,
            history_view: None,
            subscriptions_view: None,
            logs_view: None,
            prefs_view: None,
            about_view: None,
            theme_select,
            system_ytdlp: None,
            _pending_ytdlp_auto_update: None,
            taskbar_progress: Default::default(),
            subscriptions: vec![sub, playlist_sub, update_sub, home_progress_sub, ytdlp_source_sub],
        }
    }
}

/// Translated strings and navigation entries shared by the shell chrome and startup overlays.
struct ShellLabels {
    theme_header: String,
    primary_nav: [(String, AppIcon, NavPage); 7],
    utility_nav: [(String, AppIcon, NavPage); 3],
    app_update: Option<String>,
    downloading_title: String,
    updating_ytdlp: String,
    downloading_wait: String,
    ytdlp_error_title: String,
    ytdlp_error_hint: String,
    retry: String,
    browse: String,
    use_system: String,
    github: String,
    quit: String,
}

impl ShellLabels {
    fn from_state(st: &AppState) -> Self {
        let tr = &st.translations;
        let (ytdlp_error_title, ytdlp_error_hint) = if cfg!(target_os = "freebsd") {
            (
                "yt-dlp is required".to_string(),
                "After installing the package, select Try again, then Use System yt-dlp.".to_string(),
            )
        } else {
            (
                tr.t_or(
                    "errorFailedFileDownload",
                    "Failed to download necessary files. Please check your network and try again",
                )
                .to_string(),
                tr.t_or(
                    "downloadFailedHint",
                    "Could not download yt-dlp automatically. You can retry, select an existing binary, or download manually.",
                )
                .to_string(),
            )
        };

        Self {
            theme_header: tr.t_or("theme", "Theme").to_string(),
            primary_nav: [
                (
                    tr.t("navDownloads").to_string(),
                    AppIcon::NavHome,
                    NavPage::Home,
                ),
                (
                    tr.t("navSearch").to_string(),
                    AppIcon::NavSearch,
                    NavPage::Search,
                ),
                (
                    tr.t_or("navBrowser", "Browser").to_owned(),
                    AppIcon::NavBrowser,
                    NavPage::Browser,
                ),
                (
                    tr.t("navPlaylists").to_string(),
                    AppIcon::NavPlaylist,
                    NavPage::Playlist,
                ),
                (
                    tr.t("subscriptions").to_string(),
                    AppIcon::NavSubscriptions,
                    NavPage::Subscriptions,
                ),
                (
                    tr.t("history").to_string(),
                    AppIcon::NavHistory,
                    NavPage::History,
                ),
                (
                    tr.t("compressor").to_string(),
                    AppIcon::NavCompressor,
                    NavPage::Compressor,
                ),
            ],
            utility_nav: [
                (
                    tr.t("preferences").to_string(),
                    AppIcon::NavPreferences,
                    NavPage::Preferences,
                ),
                (tr.t("logs").to_string(), AppIcon::NavLogs, NavPage::Logs),
                (tr.t("about").to_string(), AppIcon::NavAbout, NavPage::About),
            ],
            app_update: st.app_update.offer().map(|offer| {
                format!(
                    "{} · v{}",
                    tr.t_or("updateAvailable", "Update available"),
                    offer.release.version,
                )
            }),
            downloading_title: tr
                .t_or("downloadingNecessaryFiles", "Downloading yt-dlp")
                .to_string(),
            updating_ytdlp: tr.t_or("updatingYtdlp", "Updating yt-dlp").to_string(),
            downloading_wait: tr
                .t_or(
                    "downloadingNecessaryFilesWait",
                    "Preparing the bundled downloader…",
                )
                .to_string(),
            ytdlp_error_title,
            ytdlp_error_hint,
            retry: tr.t_or("tryAgain", "Try again").to_string(),
            browse: tr.t_or("locateBinary", "Browse for yt-dlp...").to_string(),
            use_system: tr.t_or("useSystemBinary", "Use System yt-dlp").to_string(),
            github: tr
                .t_or("openGithubReleases", "Download from GitHub")
                .to_string(),
            quit: tr.t_or("quitApp", "Quit").to_string(),
        }
    }
}

impl MainShell {
    /// Materializes the view for the active page, creating lazily built views on first visit.
    fn render_active_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.active_page {
            NavPage::Home => self.home.clone().into_any_element(),
            NavPage::Search => self.search(window, cx).clone().into_any_element(),
            NavPage::Browser => self.browser(window, cx).clone().into_any_element(),
            NavPage::Playlist => self.playlist(window, cx).clone().into_any_element(),
            NavPage::Subscriptions => self
                .subscriptions_view
                .get_or_insert_with(|| {
                    cx.new(|cx| subscriptions_view::SubscriptionsView::new(self.state.clone(), window, cx))
                })
                .clone()
                .into_any_element(),
            NavPage::Compressor => self.compressor(window, cx).clone().into_any_element(),
            NavPage::History => self
                .history_view
                .get_or_insert_with(|| {
                    cx.new(|cx| HistoryView::new(self.state.clone(), window, cx))
                })
                .clone()
                .into_any_element(),
            NavPage::Preferences => self.preferences(window, cx).clone().into_any_element(),
            NavPage::Logs => self
                .logs_view
                .get_or_insert_with(|| cx.new(|cx| LogsView::new(self.state.clone(), cx)))
                .clone()
                .into_any_element(),
            NavPage::About => self
                .about_view
                .get_or_insert_with(|| cx.new(|_| AboutView::new(self.state.clone())))
                .clone()
                .into_any_element(),
        }
    }

    fn render_ytdlp_update_notice(
        theme: &Theme,
        labels: &ShellLabels,
        percent: Option<f32>,
    ) -> impl IntoElement {
        let heading = h_flex()
            .justify_between()
            .child(div().child(labels.updating_ytdlp.clone()))
            .children(percent.map(|value| div().child(format_update_percent(value))));
        let bar = match percent {
            Some(value) => {
                crate::progress_bar::ProgressBar::new("ytdlp-update-progress", value)
                    .into_any_element()
            }
            None => div()
                .id("ytdlp-update-progress")
                .test_support()
                .w_full()
                .h(px(8.))
                .rounded(px(4.))
                .bg(theme.muted)
                .into_any_element(),
        };
        div()
            .id("ytdlp-update-notice")
            .test_support()
            .absolute()
            .bottom(px(30.))
            .left(px(30.))
            .w(px(320.))
            .p_4()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .text_color(theme.foreground)
            .shadow_lg()
            .child(heading)
            .child(div().mt_2().child(bar))
    }
    // ── Sidebar ─────────────────────────────────────────────────────────────

    fn render_sidebar(
        &self,
        theme: &Theme,
        palette: &ThemePalette,
        collapsed: bool,
        labels: &ShellLabels,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let material = palette.uses_material_layout();
        let border = if themes::glass_style(cx) {
            theme.sidebar_border.opacity(0.38)
        } else {
            theme.sidebar_border.opacity(if material { 0.55 } else { 1.0 })
        };
        app_sidebar(
            collapsed,
            material,
            sidebar_background(palette),
            border,
            self.render_sidebar_brand(theme, collapsed, cx),
            (
                self.render_sidebar_menu(theme, &labels.primary_nav, cx),
                self.render_sidebar_menu(theme, &labels.utility_nav, cx),
            ),
            (
                self.render_theme_picker(theme, labels),
                self.render_compact_theme_picker(labels, cx),
            ),
        )
    }

    fn render_sidebar_brand(
        &self,
        theme: &Theme,
        collapsed: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let wordmark = div()
            .flex_none()
            .text_base()
            .font_semibold()
            .text_color(theme.sidebar_foreground)
            .whitespace_nowrap()
            .flex()
            .items_center()
            .child(div().text_color(theme.ring).child("yt"))
            .child("Downloader");

        h_flex_dir(cx)
            .w_full()
            .items_center()
            .child(
                div().flex_1().min_w_0().overflow_hidden().child(
                    h_flex_dir(cx)
                        .items_center()
                        .child(
                            h_flex()
                                .w(px(sidebar::COLLAPSED_INNER_WIDTH))
                                .h_8()
                                .flex_none()
                                .justify_center()
                                .child(img("images/icon.png").size_7().rounded_lg()),
                        )
                        .child(wordmark),
                ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .w(px(sidebar::COLLAPSED_INNER_WIDTH))
                    .justify_center()
                    .child(self.render_sidebar_collapse_button(theme, collapsed, cx)),
            )
    }

    fn render_sidebar_collapse_button(
        &self,
        theme: &Theme,
        collapsed: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let labels = &self.state.read(cx).translations;
        let action = if collapsed {
            labels.t_or("expandSidebar", "Expand sidebar")
        } else {
            labels.t_or("collapseSidebar", "Collapse sidebar")
        };
        let points_right = collapsed != LayoutDirection::global(cx).is_rtl();
        let chevron = if points_right {
            AppIcon::NavCollapseRight
        } else {
            AppIcon::NavCollapseLeft
        };
        let foreground = theme.sidebar_foreground;
        Button::new("sidebar-collapse-btn")
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(theme.transparent)
                    .hover(foreground.opacity(0.16))
                    .active(foreground.opacity(0.20)),
            )
            .with_size(Size::Size(px(28.)))
            .rounded(px(4.))
            .cursor_pointer()
            .accessibility_label(action.to_string())
            .tooltip(action.to_string())
            .icon(
                Icon::new(chevron)
                    .size_5()
                    .text_color(foreground.opacity(0.7)),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.state.update(cx, |st, _| {
                    st.config.sidebar_collapsed = !st.config.sidebar_collapsed;
                    st.save();
                });
                cx.notify();
            }))
    }

    fn render_sidebar_menu(
        &self,
        theme: &Theme,
        items: &[(String, AppIcon, NavPage)],
        cx: &Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .w_full()
            .gap_1()
            .children(items.iter().map(|(label, icon, page)| {
                div()
                    .when(*page == NavPage::Compressor, |row| {
                        row.mt_2()
                            .pt_2()
                            .border_t_1()
                            .border_color(theme.sidebar_border)
                    })
                    .child(self.render_nav_item(theme, label, *icon, *page, cx))
            }))
    }

    fn render_nav_item(
        &self,
        theme: &Theme,
        label: &str,
        icon: AppIcon,
        page: NavPage,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let active = self.active_page == page;
        let foreground = theme.sidebar_foreground;
        let hover = foreground.opacity(0.07);
        let accent = theme.ring;
        let selected = accent.opacity(0.14);
        let count = match page {
            NavPage::Home => self.home.read(cx).active_download_percents().count(),
            NavPage::Playlist => self
                .playlist_view
                .iter()
                .flat_map(|view| view.read(cx).active_download_percents())
                .count(),
            _ => 0,
        };
        let busy = page == NavPage::Compressor
            && self
                .compressor_view
                .as_ref()
                .is_some_and(|v| v.read(cx).has_active_compression());
        let pressed = foreground.opacity(0.16);
        let focus = theme.ring;
        let hint: SharedString = if count > 0 {
            format!("{label} ({count})").into()
        } else if busy {
            self.state
                .read(cx)
                .translations
                .t("compressionInProgress")
                .to_string()
                .into()
        } else {
            label.to_string().into()
        };
        let label = SharedString::from(label.to_owned());
        let collapsed = self.state.read(cx).config.sidebar_collapsed;
        let icon_opacity = if active {
            1.0
        } else if collapsed {
            0.8
        } else {
            0.55
        };

        let icon = h_flex()
            .w(px(sidebar::COLLAPSED_INNER_WIDTH - 2.0))
            .flex_none()
            .justify_center()
            .child(
                Icon::new(icon)
                    .size(px(if collapsed { 21. } else { 20. }))
                    .text_color(if active { accent } else { foreground.opacity(icon_opacity) }),
            );
        let text = div()
            .id(format!("sidebar-label-{page:?}"))
            .test_support()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .text_size(gpui_kit::rems(0.9375))
            .font_medium()
            .when(active, |text| text.font_semibold())
            .truncate()
            .child(label.clone());

        BaseButton::new(format!("sidebar-{page:?}"))
            .accessibility_label(hint.clone())
            .tooltip(move |window, cx| Tooltip::new(hint.clone()).build(window, cx))
            .line_height(gpui_kit::relative(1.4))
            .flex_row_dir(cx)
            .w_full()
            .h(px(42.))
            .items_center()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.transparent)
            .focus_visible(move |style| style.border_color(focus))
            .cursor_pointer()
            .when(active, |item| {
                item.bg(selected).text_color(foreground).relative().child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(10.))
                        .w(px(3.))
                        .h_5()
                        .rounded_full()
                        .bg(accent),
                )
            })
            .when(!active, |item| {
                item.text_color(foreground.opacity(0.7))
                    .hover(move |style| style.bg(hover).text_color(foreground))
                    .active(move |style| style.bg(pressed))
            })
            .child(icon)
            .child(text)
            .when(count > 0 || busy, |row| {
                let badge = if busy {
                    "•".to_owned()
                } else {
                    count.to_string()
                };
                row.relative().child(
                    div()
                        .absolute()
                        .right(px(3.))
                        .top(px(2.))
                        .px_1()
                        .rounded_full()
                        .bg(accent)
                        .text_color(theme.primary_foreground)
                        .text_xs()
                        .child(badge),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| this.switch_page(page, window, cx)))
    }

    fn render_theme_picker(&self, theme: &Theme, labels: &ShellLabels) -> impl IntoElement {
        h_flex()
            .w_full()
            .items_center()
            .gap_1()
            .border_t_1()
            .border_color(theme.sidebar_border)
            .pt_2()
            .child(Icon::new(AppIcon::NavTheme).size_5())
            .child(
                div().flex_1().min_w_0().child(
                    Select::new(&self.theme_select)
                        .accessibility_label(labels.theme_header.clone())
                        .cursor_pointer(),
                ),
            )
    }

    fn render_compact_theme_picker(
        &self,
        labels: &ShellLabels,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let current = &self.state.read(cx).config.theme;
        let active = AVAILABLE_THEMES
            .iter()
            .position(|t| t.id.eq_ignore_ascii_case(current))
            .unwrap_or(0);
        let tooltip = format!(
            "{} · {}",
            labels.theme_header, AVAILABLE_THEMES[active].label
        );
        let view = cx.weak_entity();
        Button::new("sidebar-theme-menu")
            .cursor_pointer()
            .ghost()
            .with_size(Size::Size(px(28.)))
            .size(px(40.))
            .accessibility_label(tooltip.clone())
            .tooltip(tooltip)
            .icon(AppIcon::NavTheme)
            .dropdown_menu(move |menu, _, _| {
                AVAILABLE_THEMES.iter().enumerate().fold(
                    menu.scrollable(true).max_h(px(320.)),
                    |menu, (idx, theme)| {
                        let view = view.clone();
                        menu.item(
                            PopupMenuItem::new(theme.label)
                                .checked(idx == active)
                                .on_click(move |_, _, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.state
                                            .update(cx, |state, cx| state.set_theme(theme.id, cx));
                                        cx.notify();
                                    });
                                }),
                        )
                    },
                )
            })
    }

    // ── Content & overlays ──────────────────────────────────────────────────

    fn render_shell_content(
        &self,
        active_view: AnyElement,
        labels: &ShellLabels,
        show_update_banner: bool,
        material: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let slide_page_in = !matches!(self.active_page, NavPage::Home | NavPage::Browser);

        v_flex()
            .id("shell-content")
            .test_support()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .when(material, |pane| {
                let theme = cx.theme();
                pane.bg(theme.secondary.opacity(0.38))
                    .rounded_tl(theme.radius_lg)
                    .rounded_tr(theme.radius_lg)
                    .border_t_1()
                    .border_color(theme.border.opacity(0.55))
            })
            .when_some(
                labels.app_update.clone().filter(|_| show_update_banner),
                |col, label| col.child(self.render_app_update_banner(label, cx)),
            )
            .child(div().flex_1().min_h_0().overflow_hidden().child(active_view))
            .with_animation(
                ElementId::NamedInteger("page-fade".into(), self.nav_anim_epoch),
                Animation::new(PAGE_SLIDE_DURATION).with_easing(|t| 1.0 - (1.0 - t).powi(3)),
                move |el, delta| {
                    el.opacity(0.2 + 0.8 * delta)
                        .when(slide_page_in, |el| el.pt(px(8. * (1.0 - delta))))
                },
            )
    }

    fn render_app_update_banner(&self, label: String, cx: &Context<Self>) -> impl IntoElement {
        div().px_3().pt_2().child(
            Button::new("shell-app-update")
                .cursor_pointer()
                .link()
                .with_size(Size::Small)
                .label(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    updater::show_dialog(&this.state, window, cx);
                })),
        )
    }

    fn render_ytdlp_download_overlay(theme: &Theme, labels: &ShellLabels, progress: f32) -> Div {
        let pct = progress.clamp(0.0, 1.0);

        div()
            .absolute()
            .inset_0()
            .bg(gpui_kit::black().opacity(0.55))
            .flex()
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .w(px(360.))
                    .gap_3()
                    .rounded_lg()
                    .p_6()
                    .bg(theme.background)
                    .shadow_lg()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(labels.downloading_title.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(labels.downloading_wait.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.))
                            .rounded_full()
                            .bg(theme.muted)
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(px((320. * pct).max(24.)))
                                    .rounded_full()
                                    .bg(theme.primary),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{}%", (pct * 100.0).round() as u32)),
                    ),
            )
    }

    fn render_ytdlp_error_overlay(
        &self,
        theme: &Theme,
        labels: &ShellLabels,
        has_system_ytdlp: bool,
        error: String,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let offer_recovery = error != app_state::MISSING_YTDLP_OVERRIDE;
        div()
            .id("ytdlp-error-modal")
            .test_support()
            .absolute()
            .inset_0()
            .bg(gpui_kit::black().opacity(0.55))
            .flex()
            .items_center()
            .justify_center()
            .child(
                v_flex()
                    .w(px(440.))
                    .gap_3()
                    .rounded_lg()
                    .p_6()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .whitespace_normal()
                            .child(labels.ytdlp_error_title.clone()),
                    )
                    .when(offer_recovery, |modal| {
                        modal.child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .whitespace_normal()
                                .child(labels.ytdlp_error_hint.clone()),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .p_2()
                            .rounded_md()
                            .bg(theme.secondary)
                            .text_xs()
                            .text_color(theme.danger)
                            .whitespace_normal()
                            .child(error),
                    )
                    .when(offer_recovery, |modal| {
                        modal.child(self.render_ytdlp_recovery_actions(labels, has_system_ytdlp, cx))
                    })
                    .child(self.render_ytdlp_error_footer(labels, cx)),
            )
    }

    fn render_ytdlp_recovery_actions(
        &self,
        labels: &ShellLabels,
        has_system_ytdlp: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        v_flex()
            .w_full()
            .gap_2()
            .child(overlay_action_slot(
                "ytdlp-retry-btn",
                Button::new("ytdlp-retry-action")
                    .cursor_pointer()
                    .primary()
                    .w_full()
                    .icon(IconName::RefreshCw)
                    .label(labels.retry.clone())
                    .on_click(cx.listener(|this, _, _, cx| this.start_ytdlp_download(cx))),
            ))
            .child(overlay_action_slot(
                "ytdlp-browse-btn",
                Button::new("ytdlp-browse-action")
                    .cursor_pointer()
                    .outline()
                    .w_full()
                    .icon(IconName::FolderOpen)
                    .label(labels.browse.clone())
                    .on_click(cx.listener(|this, _, _, cx| this.browse_ytdlp_fallback(cx))),
            ))
            .when(has_system_ytdlp, |col| {
                col.child(overlay_action_slot(
                    "ytdlp-system-btn",
                    Button::new("ytdlp-system-action")
                        .cursor_pointer()
                        .outline()
                        .w_full()
                        .label(labels.use_system.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.use_system_ytdlp_fallback(cx))),
                ))
            })
    }

    fn render_ytdlp_error_footer(
        &self,
        labels: &ShellLabels,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        h_flex_dir(cx)
            .w_full()
            .items_center()
            .justify_between()
            .pt_1()
            .when(!cfg!(target_os = "freebsd"), |row| {
                row.child(
                    Button::new("ytdlp-github-btn")
                        .cursor_pointer()
                        .link()
                        .with_size(Size::Small)
                        .icon(IconName::ExternalLink)
                        .label(labels.github.clone())
                        .on_click(|_, _, cx| {
                            cx.open_url("https://github.com/yt-dlp/yt-dlp/releases");
                        }),
                )
            })
            .child(
                Button::new("ytdlp-quit-btn")
                    .cursor_pointer()
                    .link()
                    .with_size(Size::Small)
                    .label(labels.quit.clone())
                    .on_click(|_, _, cx| {
                        cx.quit();
                    }),
            )
    }
}

fn format_update_percent(value: f32) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}%")
    } else {
        format!("{value:.1}%")
    }
}

/// Wraps a startup-overlay action in a testable, full-width slot.
fn overlay_action_slot(id: &'static str, button: impl IntoElement) -> impl IntoElement {
    div().id(id).test_support().w_full().child(button)
}

impl Render for MainShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let theme = state.config.theme.clone();
        sync_theme_select(&self.theme_select, &theme, window, cx);
        let active_view = self.render_active_page(window, cx);
        let labels = ShellLabels::from_state(self.state.read(cx));
        let (collapsed, palette, downloading, download_error, update_snapshot) = {
            let st = self.state.read(cx);
            (
                st.config.sidebar_collapsed,
                themes::active_palette_or(&st.config.theme, cx),
                st.ytdlp_download_progress,
                st.ytdlp_download_error.clone(),
                st.ytdlp_update.snapshot(),
            )
        };
        let (update_downloading, update_percent) = update_snapshot;
        if self.active_page == NavPage::Browser && let Some(view) = &self.browser_view {
            let blocked = update_downloading || downloading.is_some() || download_error.is_some()
                || window.has_active_dialog(cx) || window.has_active_sheet(cx);
            view.update(cx, |browser, cx| browser.set_blocked(blocked, cx));
        }
        let show_update_banner =
            !cfg!(target_os = "macos") && self.active_page != NavPage::Preferences;
        let has_system_ytdlp = self.system_ytdlp.is_some();
        let theme = cx.theme().clone();

        div()
            .relative()
            .size_full()
            .text_start(cx)
            .child(
                h_flex_dir(cx)
                    .size_full()
                    .bg(window_background(&palette))
                    .child(self.render_sidebar(&theme, &palette, collapsed, &labels, cx))
                    .child(self.render_shell_content(
                        active_view,
                        &labels,
                        show_update_banner,
                        palette.uses_material_layout(),
                        cx,
                    )),
            )
            .when(update_downloading, |el| {
                el.child(Self::render_ytdlp_update_notice(
                    &theme,
                    &labels,
                    update_percent,
                ))
            })
            .when_some(downloading, |el, progress| {
                el.child(Self::render_ytdlp_download_overlay(
                    &theme, &labels, progress,
                ))
            })
            .when_some(download_error, |el, error| {
                el.child(self.render_ytdlp_error_overlay(&theme, &labels, has_system_ytdlp, error, cx))
            })
    }
}


fn initial_window_bounds(cfg: &ytdownloader_core::config::AppConfig, cx: &gpui_kit::App) -> WindowBounds {
    let bounds = cfg
        .saved_window_bounds()
        .map(|(x, y, w, h)| Bounds::new(point(px(x), px(y)), size(px(w), px(h))))
        .unwrap_or_else(|| Bounds::centered(None, size(px(1020.), px(760.)), cx));
    if cfg.is_window_maximized() {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    }
}

#[derive(Clone)]
struct ActiveWindow {
    handle: gpui_kit::AnyWindowHandle,
    shell: Entity<MainShell>,
    native: Option<NativeWindow>,
}

type WindowAction = Box<dyn FnOnce(&mut MainShell, &mut Window, &mut Context<MainShell>)>;

struct WindowActivation {
    token: String,
    action: WindowAction,
}

/// App-scoped tray & main-window coordinator so tray state and event handlers outlive
/// individual windows (essential on Linux Wayland, where closing to tray destroys the window
/// and reopening creates a new one).
#[derive(Clone)]
struct TrayAppRuntime {
    state: Entity<AppState>,
    active_window: Rc<RefCell<Option<ActiveWindow>>>,
    // Present while window creation is in flight, even if no activation is waiting.
    pending_activations: Rc<RefCell<Option<Vec<WindowActivation>>>>,
    tray: Rc<RefCell<TrayController>>,
    hotkey: Rc<RefCell<HotkeyController>>,
    quitting: Arc<AtomicBool>,
}

fn main_window_options(window_bounds: WindowBounds) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(window_bounds),
        window_min_size: Some(size(px(680.), px(500.))),
        app_id: Some(taskbar_progress::DESKTOP_APP_ID.into()),
        // X11 panels can use the window icon when an AppImage has no installed desktop entry.
        #[cfg(any(test, target_os = "linux", target_os = "freebsd"))]
        icon: image::load_from_memory_with_format(assets::APP_ICON_PNG, image::ImageFormat::Png)
            .ok()
            .map(|icon| Arc::new(icon.thumbnail(128, 128).into_rgba8())),
        titlebar: Some(TitlebarOptions {
            title: Some(APP_DISPLAY_NAME.into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn open_main_window(
    runtime: &TrayAppRuntime,
    cx: &mut gpui_kit::App,
    activations: Vec<WindowActivation>,
) {
    *runtime.pending_activations.borrow_mut() = Some(activations);
    let window_bounds = initial_window_bounds(&runtime.state.read(cx).config, cx);
    let palette = themes::palette_for(&runtime.state.read(cx).config.theme);
    let options = main_window_options(window_bounds);

    let rt_close = runtime.clone();
    let state_for_build = runtime.state.clone();
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        themes::set_window_theme(window, palette);
        let native = NativeWindow::from_window(window);
        let shell = cx.new(|cx| {
            let (missing_ytdlp, startup_error) = {
                let st = state_for_build.read(cx);
                (st.binaries.yt_dlp.is_none(), st.missing_ytdlp_source_error())
            };
            let mut shell = MainShell::new(state_for_build.clone(), window, cx);
            if let Some(error) = startup_error {
                state_for_build.update(cx, |st, _| st.ytdlp_download_error = Some(error));
            } else if missing_ytdlp {
                shell.start_ytdlp_download(cx);
            } else {
                shell.start_ytdlp_auto_update(cx);
            }
            shell
        });

        let shell_on_close = shell.clone();
        window.on_window_should_close(cx, move |window, cx| {
            let wb = window.window_bounds();
            let maximized = matches!(wb, WindowBounds::Maximized(_)) || window.is_maximized();
            let b = wb.get_bounds();
            let unit = px(1.0);
            let (close_to_tray, labels) = rt_close.state.update(cx, |st, _| {
                st.config.set_window_bounds(
                    b.origin.x / unit,
                    b.origin.y / unit,
                    b.size.width / unit,
                    b.size.height / unit,
                );
                st.config.set_window_maximized(maximized);
                st.save();
                (
                    st.config.close_to_tray,
                    TrayLabels::from_translations(&st.translations),
                )
            });

            match tray::close_behavior(
                rt_close.quitting.load(Ordering::Acquire),
                close_to_tray,
                native,
            ) {
                CloseBehavior::HideInPlace(w) => {
                    rt_close.tray.borrow_mut().set_enabled(true, labels);
                    tray::hide_window(w);
                    false
                }
                CloseBehavior::CloseKeepAlive => {
                    if shell_on_close.read(cx).has_active_work(cx) {
                        // Closing the Wayland surface would drop the job views.
                        // Minimize while work is active so their receivers stay alive.
                        rt_close.tray.borrow_mut().set_enabled(true, labels);
                        window.minimize_window();
                        return false;
                    }
                    // Wayland cannot hide/unhide a `wl_surface` in-place; drop our window handle
                    // while `QuitMode::Explicit` keeps the process and D-Bus tray alive.
                    rt_close.tray.borrow_mut().set_enabled(true, labels);
                    *rt_close.active_window.borrow_mut() = None;
                    true
                }
                CloseBehavior::QuitApp => {
                    rt_close.quitting.store(true, Ordering::Release);
                    rt_close.hotkey.borrow_mut().shutdown();
                    rt_close.tray.borrow_mut().shutdown();
                    *rt_close.active_window.borrow_mut() = None;
                    cx.quit();
                    true
                }
            }
        });

        shell
    });

    let runtime = runtime.clone();
    cx.spawn(async move |cx| {
        let opened = opening.await;
        let activations = runtime.pending_activations.borrow_mut().take();
        if runtime.quitting.load(Ordering::Acquire) {
            return Ok(());
        }

        let (handle, shell) = opened?;
        cx.update(|cx| -> gpui_kit::Result<()> {
            let native = handle.update(cx, |_, window, cx| {
                gpui_kit::base::Root::update(window, cx, |root, _, cx| {
                    // The shell paints the canvas. A solid Kit root masks the native backdrop.
                    root.style().background = Some(gpui_kit::transparent_black().into());
                    cx.notify();
                });
                NativeWindow::from_window(window)
            })?;

            let active = ActiveWindow {
                handle,
                shell,
                native,
            };
            *runtime.active_window.borrow_mut() = Some(active.clone());
            for activation in activations.into_iter().flatten() {
                activate_main_window(&active, cx, &activation.token, activation.action);
            }
            Ok(())
        })
    })
    .detach_and_log_err(cx);
}

fn focus_main_window(
    runtime: &TrayAppRuntime,
    cx: &mut gpui_kit::App,
    on_ready: impl FnOnce(&mut MainShell, &mut Window, &mut Context<MainShell>) + 'static,
) {
    focus_main_window_with_token(runtime, cx, "", on_ready);
}

fn focus_main_window_with_token(
    runtime: &TrayAppRuntime,
    cx: &mut gpui_kit::App,
    activation_token: &str,
    on_ready: impl FnOnce(&mut MainShell, &mut Window, &mut Context<MainShell>) + 'static,
) {
    // Clone out before `update` so `active_window` is never borrowed across window callbacks.
    let active = runtime.active_window.borrow().clone();
    if let Some(active) = active {
        activate_main_window(&active, cx, activation_token, on_ready);
        return;
    }

    let activation = WindowActivation {
        token: activation_token.to_owned(),
        action: Box::new(on_ready),
    };
    if let Some(pending) = runtime.pending_activations.borrow_mut().as_mut() {
        pending.push(activation);
        return;
    }
    open_main_window(runtime, cx, vec![activation]);
}

fn activate_main_window(
    active: &ActiveWindow,
    cx: &mut gpui_kit::App,
    activation_token: &str,
    on_ready: impl FnOnce(&mut MainShell, &mut Window, &mut Context<MainShell>),
) {
    if let Some(native) = active.native {
        tray::show_and_focus_window(native);
    }
    let _ = active.handle.update(cx, |_, window, cx| {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        let activated = wayland::activate(window, activation_token).is_some();
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        let activated = {
            let _ = activation_token;
            false
        };
        if !activated {
            window.activate_window();
        }
        active.shell.update(cx, |shell, cx| {
            shell.taskbar_progress.reapply(window);
            on_ready(shell, window, cx);
        });
    });
}

fn apply_tray_action(action: TrayAction, runtime: &TrayAppRuntime, cx: &mut gpui_kit::App) {
    if matches!(action, TrayAction::Quit) {
        runtime.quitting.store(true, Ordering::Release);
        runtime.hotkey.borrow_mut().shutdown();
        runtime.tray.borrow_mut().shutdown();
        cx.quit();
        return;
    }

    focus_main_window(runtime, cx, move |shell, window, cx| match action {
        TrayAction::ShowWindow | TrayAction::Quit => {}
        TrayAction::PasteVideoLink => {
            shell.switch_page(NavPage::Home, window, cx);
            shell.home.update(cx, |home, cx| home.paste_and_fetch(window, cx));
        }
        TrayAction::OpenPlaylist => {
            shell.switch_page(NavPage::Playlist, window, cx);
        }
    });
}

fn show_manual_app_update(
    state: &Entity<AppState>,
    version: &str,
    url: String,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) {
    let tr = &state.read(cx).translations;
    let title = format!(
        "{} · v{version}",
        tr.t_or("updateAvailable", "Update available"),
    );
    let detail = tr.t("appUpdateMacManual").to_owned();
    let buttons = [
        gpui_kit::PromptButton::ok(tr.t_or("openGithubReleases", "Download from GitHub").to_owned()),
        gpui_kit::PromptButton::cancel(tr.t_or("later", "Later").to_owned()),
    ];
    let answer = window.prompt(gpui_kit::PromptLevel::Info, &title, Some(&detail), &buttons, cx);
    cx.spawn(async move |cx| {
        if matches!(answer.await, Ok(0)) {
            cx.update(|cx| cx.open_url(&url));
        }
    })
    .detach();
}

fn install_app_update(runtime: &TrayAppRuntime, cx: &mut gpui_kit::App) {
    let active = runtime.active_window.borrow().clone();
    let Some(active) = active else {
        return;
    };
    if active.shell.read(cx).has_active_work(cx) {
        let label = runtime
            .state
            .read(cx)
            .translations
            .t_or(
                "appUpdateWaitForJobs",
                "Finish or cancel active downloads and compression jobs before installing the update.",
            )
            .to_owned();
        let _ = active.handle.update(cx, |_, window, cx| {
            window.push_notification(
                Notification::new()
                    .with_type(NotificationType::Warning)
                    .message(label),
                cx,
            );
        });
        return;
    }
    let started = runtime.state.update(cx, |state, cx| {
        if !matches!(state.app_update, updater::Status::Ready(..)) {
            return false;
        }
        let updater::Status::Ready(_, dir) = std::mem::take(&mut state.app_update) else {
            return false;
        };
        if let Err(error) = updater::start_installer(dir) {
            state.app_update = updater::Status::Error(error);
            cx.notify();
            return false;
        }
        state.save();
        true
    });
    if started {
        apply_tray_action(TrayAction::Quit, runtime, cx);
    }
}

fn apply_hotkey_trigger(runtime: &TrayAppRuntime, cx: &mut gpui_kit::App) {
    focus_main_window(runtime, cx, |shell, window, cx| {
        shell.switch_page(NavPage::Home, window, cx);
        if let Some(url) = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            shell
                .home
                .update(cx, |home, cx| home.open_video_url(url, window, cx));
        }
    });
}

fn sync_hotkey_with_state(
    runtime: &TrayAppRuntime,
    paused: Option<bool>,
    cx: &mut gpui_kit::App,
) {
    let (enabled, accel) = {
        let cfg = &runtime.state.read(cx).config;
        (cfg.global_hotkey_enabled, cfg.global_hotkey_accelerator.clone())
    };
    let res = {
        let mut controller = runtime.hotkey.borrow_mut();
        match paused {
            Some(p) => controller.set_paused(p, enabled, &accel),
            None => controller.sync(enabled, &accel),
        }
    };
    match res {
        Ok(Some(reg)) => runtime.state.read(cx).logs.push(
            LogLevel::Info,
            "hotkey",
            format!("Registered global hotkey: {reg}"),
        ),
        Ok(None) => {}
        Err(err) => runtime.state.read(cx).logs.push(LogLevel::Warn, "hotkey", err),
    }
}

fn main() {
    // WebView2 is an HWND child. GPUI DirectComposition otherwise paints the main
    // window above it. Set this before starting any threads or creating a window.
    #[cfg(windows)]
    unsafe { std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "1") };
    let mut args = std::env::args_os().skip(1);
    let mut startup_update_error = None;
    if let Some(arg) = args.next() {
        if arg == updater::APPLY_ARG {
            if let Some(dir) = args.next()
                && let Err(error) = updater::apply_staged(&PathBuf::from(dir))
            {
                eprintln!("{error}");
            }
            return;
        }
        if arg == updater::ERROR_ARG {
            startup_update_error = args.next().map(|arg| arg.to_string_lossy().into_owned());
        }
    }
    let data_dir = user_data_dir();
    let _instance_lock = match acquire_single_instance_lock() {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            if let Err(error) = instance_activation::request(&data_dir) {
                eprintln!("Could not activate the running {APP_DISPLAY_NAME} window: {error}");
            }
            return;
        }
        Err(error) => {
            eprintln!("Could not acquire the {APP_DISPLAY_NAME} instance lock: {error}");
            return;
        }
    };
    // Only the primary instance may reclaim abandoned private cookie inputs;
    // a secondary process must never remove files an active download is using.
    if ytdownloader_core::config::cleanup_abandoned_cookie_inputs().is_err() {
        eprintln!("Could not clean up abandoned private cookie inputs.");
    }
    #[cfg(windows)]
    let _primary_pid = match instance_activation::windows_foreground::PrimaryPid::publish(&data_dir) {
        Ok(pid) => Some(pid),
        Err(error) => {
            eprintln!("Could not publish the {APP_DISPLAY_NAME} process ID: {error}");
            None
        }
    };

    // Overlap settings and binary discovery with native platform initialization.
    let startup_state = std::thread::Builder::new()
        .name("startup-state".into())
        .spawn(AppState::load);

    // Keep the app alive when the last window closes on Wayland (`QuitMode::Default` quits on
    // last window close on Windows & Linux); actual exits call `cx.quit()` explicitly.
    #[cfg(target_os = "linux")]
    let app = if std::env::var("YTDOWNLOADER_BROWSER_X11").as_deref() == Ok("1") {
        gpui_kit::platform::linux(gpui_kit::WindowingModes::X11)
    } else {
        gpui_kit::application()
    };
    #[cfg(not(target_os = "linux"))]
    let app = gpui_kit::application();
    let app = app
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .with_assets(AppAssets)
        .with_http_client(std::sync::Arc::new(http_img::ThumbnailHttpClient));

    // Clicking the macOS Dock icon while hidden routes through the same tray restore flow.
    app.on_reopen(|_| tray::request_show_window());

    app.run(move |cx| {
        gpui_kit::init(cx);
        register_app_fonts(cx);
        let mut state_val = match startup_state {
            Ok(worker) => worker
                .join()
                .unwrap_or_else(|error| std::panic::resume_unwind(error)),
            Err(_) => AppState::load(),
        };
        let show_update_error = startup_update_error.is_some();
        if let Some(error) = startup_update_error {
            state_val.logs.push(LogLevel::Error, "updater", error.clone());
            state_val.app_update = updater::Status::Error(error);
        }
        let theme_id = state_val.config.theme.clone();
        let initial_tray_enabled = state_val.config.close_to_tray;
        let initial_tray_labels = TrayLabels::from_translations(&state_val.translations);
        apply_theme(&theme_id, cx);
        apply_zoom(state_val.config.zoom_factor(), cx);
        state_val.sync_layout_direction(cx);
        let state = cx.new(|_| state_val);

        let binaries = state.read(cx).binaries.clone();
        AppState::probe_binaries_async(&state, Some(binaries), cx);
        let state_for_history = state.clone();
        let history_task = cx
            .background_executor()
            .spawn(async { DownloadHistory::load() });
        cx.spawn(async move |cx| {
            let history = history_task.await;
            state_for_history.update(cx, |st, cx| {
                st.apply_loaded_history(history);
                subscriptions::start(st, cx);
                cx.notify();
            });
        })
        .detach();

        let (tray, tray_rx) = TrayController::new(initial_tray_enabled, initial_tray_labels);
        let (hotkey, hotkey_rx) = HotkeyController::new();
        let runtime = TrayAppRuntime {
            state: state.clone(),
            active_window: Rc::new(RefCell::new(None)),
            pending_activations: Rc::new(RefCell::new(None)),
            tray: Rc::new(RefCell::new(tray)),
            hotkey: Rc::new(RefCell::new(hotkey)),
            quitting: Arc::new(AtomicBool::new(false)),
        };

        if show_update_error {
            focus_main_window(&runtime, cx, |shell, window, cx| {
                shell.switch_page(NavPage::Preferences, window, cx);
            });
        } else {
            open_main_window(&runtime, cx, Vec::new());
        }
        sync_hotkey_with_state(&runtime, None, cx);

        let rt_sync = runtime.clone();
        cx.subscribe(&state, move |_, ev: &AppStateEvent, cx| match ev {
            AppStateEvent::SyncTray => {
                let st = rt_sync.state.read(cx);
                rt_sync.tray.borrow_mut().set_enabled(
                    st.config.close_to_tray,
                    TrayLabels::from_translations(&st.translations),
                );
            }
            AppStateEvent::SyncHotkey => sync_hotkey_with_state(&rt_sync, None, cx),
            AppStateEvent::SetHotkeyPaused(paused) => {
                sync_hotkey_with_state(&rt_sync, Some(*paused), cx);
            }
            AppStateEvent::InstallAppUpdate => install_app_update(&rt_sync, cx),
            AppStateEvent::YtDlpSourceChanged | AppStateEvent::YtDlpUpdateFinished => {}
            AppStateEvent::ShowAppUpdate => {
                let active = rt_sync.active_window.borrow().clone();
                if let Some(active) = active {
                    let _ = active.handle.update(cx, |_, window, cx| {
                        if cfg!(target_os = "macos") {
                            if let Some(offer) = rt_sync.state.read(cx).app_update.offer() {
                                let version = offer.release.version.to_string();
                                let url = offer.release.url();
                                show_manual_app_update(&rt_sync.state, &version, url, window, cx);
                            }
                        } else {
                            updater::show_dialog(&rt_sync.state, window, cx);
                        }
                    });
                }
            }
        })
        .detach();
        if !show_update_error && state.read(cx).config.auto_update {
            updater::check(&state, cx);
        }

        let rt_quit = runtime.clone();
        cx.on_app_quit(move |cx| {
            rt_quit.quitting.store(true, Ordering::Release);
            let coordinator = rt_quit.state.update(cx, |st, _| st.feeds.stop());
            let stop_children = cx.background_executor().spawn(async move {
                CancelHandle::cancel_all_for_exit();
                if let Some(thread) = coordinator {
                    let _ = thread.join();
                }
            });
            rt_quit.state.update(cx, |st, _| st.flush_history());
            rt_quit.hotkey.borrow_mut().shutdown();
            rt_quit.tray.borrow_mut().shutdown();
            stop_children
        })
        .detach();

        let rt_tray = runtime.clone();
        cx.spawn(async move |cx| {
            while let Ok(action) = tray_rx.recv().await {
                cx.update(|cx| apply_tray_action(action, &rt_tray, cx));
            }
        })
        .detach();

        let rt_activation = runtime.clone();
        let (activation_tx, activation_rx) = async_channel::bounded(1);
        let executor = cx.background_executor().clone();
        let activation_watcher = cx.background_executor().spawn(async move {
            let mut reported_error = false;
            loop {
                match instance_activation::take_request(&data_dir) {
                    Ok(request) => {
                        reported_error = false;
                        if let Some(token) = request
                            && activation_tx.send(token).await.is_err()
                        {
                            break;
                        }
                    }
                    Err(error) if !reported_error => {
                        eprintln!("Could not read the {APP_DISPLAY_NAME} activation request: {error}");
                        reported_error = true;
                    }
                    Err(_) => {}
                }
                executor.timer(Duration::from_millis(200)).await;
            }
        });
        cx.spawn(async move |cx| {
            let _watcher = activation_watcher;
            while let Ok(token) = activation_rx.recv().await {
                cx.update(|cx| {
                    if !rt_activation.quitting.load(Ordering::Acquire) {
                        focus_main_window_with_token(&rt_activation, cx, &token, |_, _, _| {});
                    }
                });
            }
        })
        .detach();

        cx.spawn(async move |cx| {
            while let Ok(id) = hotkey_rx.recv().await {
                cx.update(|cx| {
                    if runtime.hotkey.borrow().is_active_id(id) {
                        apply_hotkey_trigger(&runtime, cx);
                    }
                });
            }
        })
        .detach();
    });
}

#[cfg(test)]
mod ui_tests {
    use super::*;
    use gpui_kit::base::LayoutDirection;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{TestAppContext, base::Root};

    pub(super) const DEFAULT_TEST_WINDOW_SIZE: gpui_kit::Size<gpui_kit::Pixels> =
        size(px(1536.), px(1080.));

    pub(super) fn open_test_window<V: Render>(
        cx: &mut TestAppContext,
        window_size: gpui_kit::Size<gpui_kit::Pixels>,
        build: impl FnOnce(&mut Window, &mut gpui_kit::App) -> Entity<V>,
    ) -> (gpui_kit::WindowHandle<Root>, Entity<V>) {
        let window = cx.open_window(window_size, |window, cx| {
            let view = build(window, cx);
            Root::new(view, window, cx)
        });
        let view = window
            .root(cx)
            .expect("test window root")
            .read_with(cx, |root, _| {
                root.view()
                    .clone()
                    .downcast::<V>()
                    .ok()
                    .expect("test window content")
            });
        (window, view)
    }

    #[test]
    fn main_window_provides_an_icon_for_x11_panels() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(1020.), px(760.)));
        let options = main_window_options(WindowBounds::Windowed(bounds));
        let icon = options.icon.expect("main window should supply its icon to X11");
        assert_eq!(icon.dimensions(), (128, 128));
    }

    fn open_shell(cx: &mut TestAppContext) -> (gpui_kit::WindowHandle<Root>, Entity<MainShell>) {
        let state = cx.update(|cx| {
            gpui_kit::init(cx);
            register_app_fonts(cx);
            let mut st = AppState::new_for_test();
            st.config.theme = "frappe".into();
            apply_theme(&st.config.theme, cx);
            apply_zoom(st.config.zoom_factor(), cx);
            st.sync_layout_direction(cx);
            cx.new(|_| st)
        });
        open_test_window(cx, size(px(1020.), px(760.)), |window, cx| {
            cx.new(|cx| MainShell::new(state, window, cx))
        })
    }

    #[gpui_kit::test]
    fn app_update_dialog_reflects_download_errors_and_can_be_dismissed(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);
        cx.update_window(window.into(), |_, window, cx| {
            let state = shell.read(cx).state.clone();
            updater::show_dialog(&state, window, cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.try_find("app-update-error").is_none());

            state.update(cx, |state, cx| {
                state.app_update = updater::Status::Error("Download interrupted".into());
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find("app-update-error").is_some());

            window.click("app-update-later", cx);
            assert!(!window.has_active_dialog(cx));
            assert_eq!(shell.read(cx).active_page, NavPage::Home);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn manual_update_popup_opens_only_the_chosen_release(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);
        let url = format!("{}/tag/v1.2.3", ytdownloader_core::updater::RELEASES);
        let show_popup = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let state = shell.read(cx).state.clone();
                window
                    .update(cx, |_, window, cx| {
                        show_manual_app_update(&state, "1.2.3", url.clone(), window, cx);
                    })
                    .unwrap();
            });
        };
        show_popup(cx);
        let (title, detail) = cx.pending_prompt().expect("update popup");
        assert!(title.contains("v1.2.3"));
        assert!(detail.contains("install the new version manually"));
        cx.simulate_prompt_answer("Later");
        cx.run_until_parked();
        assert_eq!(cx.opened_url(), None);

        show_popup(cx);
        cx.simulate_prompt_answer("Download from GitHub");
        cx.run_until_parked();
        assert_eq!(cx.opened_url().as_deref(), Some(url.as_str()));
    }

    #[gpui_kit::test]
    fn glass_preserves_the_standard_home_layout(cx: &mut TestAppContext) {
        let (window, _) = open_shell(cx);
        cx.update_window(window.into(), |_, window, cx| {
            let measure = |window: &mut Window, cx: &mut gpui_kit::App| {
                window.render_frame(cx);
                [
                    "app-sidebar",
                    "shell-content",
                    "mode-single-btn",
                    "paste-url-face",
                    "home-empty-state",
                ]
                .map(|id| window.find(id).bounds())
            };
            let standard = measure(window, cx);
            apply_theme(themes::GLASS_THEME_ID, cx);
            assert_eq!(measure(window, cx), standard);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn subscriptions_page_opens_form_and_confirms_removal(cx: &mut TestAppContext) {
        use ytdownloader_core::subscriptions::{Settings, Snapshot, Status};
        let (window, shell) = open_shell(cx);
        let expanded = cx.update_window(window.into(), |_, window, cx| {
            let state = shell.read(cx).state.clone();
            cx.set_reduce_motion(false);
            state.update(cx, |st, _| st.feeds.loaded = true);
            shell.update(cx, |shell, cx| shell.switch_page(NavPage::Subscriptions, window, cx));
            window.render_frame(cx);
            window.render_frame(cx);
            let form = window.find("subscription-form").bounds();
            let save = window.find("save-sub").bounds();
            assert!(form.size.height > px(300.) && save.bottom() <= form.bottom());
            let height = window.find("first-sub").bounds().top();
            window.click("new-sub", cx);
            window.render_frame(cx);
            height
        }).unwrap();
        let mut positions = Vec::new();
        for _ in 0..24 {
            cx.executor().advance_clock(Duration::from_millis(24));
            cx.update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
                positions.push(window.find("first-sub").bounds().top());
            }).unwrap();
        }
        let collapsed = positions[23];
        assert!(expanded - collapsed > px(300.), "{positions:?}");
        assert!(positions.iter().any(|&y| y > collapsed && y < expanded));
        cx.update_window(window.into(), |_, window, cx| {
            let state = shell.read(cx).state.clone();
            state.update(cx, |st, cx| {
                st.feeds.rows.push(Snapshot {
                    id: "channel".into(),
                    url: "https://www.youtube.com/@example".into(),
                    title: "Channel".into(),
                    settings: Settings {
                        directory: st.download_dir().display().to_string(),
                        name: "Test channel".into(),
                        interval_minutes: 60,
                        download_options: Default::default(),
                    },
                    first_check_includes_older: Some(true),
                    enabled: false,
                    last_checked_at: None,
                    pending_count: 2,
                    status: Status::Idle,
                    missing: Some(Arc::new(vec![])),
                });
                cx.notify();
            });
            window.render_frame(cx);
            window.render_frame(cx);
            assert!(window.try_find("resume-channel").is_some());
            window.click("resume-channel", cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            window.click("cancel", cx);
            window.render_frame(cx);
            assert!(!state.read(cx).feeds.rows[0].enabled);
            window.click("remove-channel", cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            window.click("cancel", cx);
            assert_eq!(state.read(cx).feeds.rows.len(), 1);
        }).unwrap();
    }

    #[gpui_kit::test]
    fn sidebar_utility_links_are_grouped_at_the_bottom(cx: &mut TestAppContext) {
        let (window, _) = open_shell(cx);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let sidebar = window.find("app-sidebar").bounds();
            let history = window.find("sidebar-label-History").bounds();
            let preferences = window.find("sidebar-label-Preferences").bounds();
            let about = window.find("sidebar-label-About").bounds();

            assert!(preferences.top() > history.bottom() + px(100.));
            assert!(about.top() > preferences.bottom());
            assert!(about.bottom() > sidebar.bottom() - px(100.));
            assert!(about.bottom() < sidebar.bottom());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn sidebar_width_clips_navigation_labels(cx: &mut TestAppContext) {
        let (window, _) = open_shell(cx);
        let measure = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                (
                    window.find("app-sidebar").bounds().size.width,
                    window.find("sidebar-label-Home").bounds(),
                    window.try_find("sidebar-theme-menu").is_some(),
                )
            })
            .unwrap()
        };
        let toggle = |cx: &mut TestAppContext| {
            cx.update_window(window.into(), |_, window, cx| {
                window.click("sidebar-collapse-btn", cx);
                window.render_frame(cx);
            })
            .unwrap();
        };

        let (expanded_width, expanded_label, _) = measure(cx);
        toggle(cx);
        let (start_width, start_label, _) = measure(cx);
        assert_eq!(start_width, expanded_width);
        assert_eq!(start_label, expanded_label);

        cx.executor().advance_clock(Duration::from_millis(100));
        let (mid_width, mid_label, palette_visible) = measure(cx);
        assert!(mid_width > px(64.) && mid_width < expanded_width);
        assert!(mid_label.size.width > px(0.) && mid_label.size.width < expanded_label.size.width);
        assert_eq!(mid_label.origin, expanded_label.origin);
        assert!(!palette_visible);

        cx.executor().advance_clock(Duration::from_millis(300));
        let (collapsed_width, collapsed_label, palette_visible) = measure(cx);
        assert_eq!(collapsed_width, px(64.));
        assert_eq!(collapsed_label.size.width, px(0.));
        assert!(palette_visible);

        toggle(cx);
        cx.executor().advance_clock(Duration::from_millis(100));
        let (reopening_width, reopening_label, _) = measure(cx);
        assert!(reopening_width > collapsed_width && reopening_width < expanded_width);
        assert!(reopening_label.size.width > px(0.));
    }

    #[gpui_kit::test]
    fn home_paste_button_stays_in_place_on_open(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);
        let paste_bounds = |window: &Window| window.find("paste-url-hero").bounds();
        let initial = cx
            .update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                paste_bounds(window)
            })
            .unwrap();

        cx.executor().advance_clock(PAGE_SLIDE_DURATION);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(paste_bounds(window), initial, "Paste moved after startup");

            shell.update(cx, |s, cx| s.switch_page(NavPage::Playlist, window, cx));
            window.render_frame(cx);
            shell.update(cx, |s, cx| s.switch_page(NavPage::Home, window, cx));
            window.render_frame(cx);
            assert_eq!(paste_bounds(window), initial, "Paste moved on return to Home");
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn shell_navigation_and_download_thumbnail_render(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("paste-url-hero").is_some());
            assert_eq!(shell.read(cx).active_page, NavPage::Home);

            let home_entity = shell.read(cx).home.clone();
            home_entity.update(cx, |h, cx| {
                h.push_test_download(
                    "Sample Video",
                    "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg",
                    false,
                    cx,
                );
            });
            window.render_frame(cx);
            assert!(window.try_find(("dl-card", 9999_u64)).is_some());
            assert!(window.try_find(("dl-thumb", 9999_u64)).is_some());
            window.hover(("open-thumb", 9999_u64), cx);
            assert!(window.try_find(("open-thumb", 9999_u64)).is_some());
            assert!(window.try_find(("dl-progress", 9999_u64)).is_some());

            shell.update(cx, |s, cx| s.switch_page(NavPage::Logs, window, cx));
            shell.read(cx).state.read(cx).logs.push(
                ytdownloader_core::logs::LogLevel::Info,
                "app",
                "App initialized",
            );
            shell.read(cx).state.read(cx).logs.push(
                ytdownloader_core::logs::LogLevel::Info,
                "ytdlp",
                "This is a very long diagnostic log line with lots of arguments --format bestvideo+bestaudio --merge-output-format mp4 https://www.youtube.com/watch?v=dQw4w9WgXcQ that must wrap cleanly inside the log viewer without pushing the header buttons off-screen",
            );
            window.render_frame(cx);
            assert_eq!(shell.read(cx).active_page, NavPage::Logs);
            assert_eq!(shell.read(cx).nav_anim_epoch, 1);
            let report_bounds = window.find("report-issue-btn").bounds();
            assert!(
                report_bounds.right() <= px(1020.),
                "report button overflowed window: {report_bounds:?}"
            );
            let first_msg_bounds = window.find(("log-msg", 0usize)).bounds();
            let msg_bounds = window.find(("log-msg", 1usize)).bounds();
            assert!(first_msg_bounds.top() < msg_bounds.top());
            assert!(
                msg_bounds.right() <= px(1020.) && msg_bounds.size.height > px(24.),
                "long log line failed to wrap inside viewport: {msg_bounds:?}"
            );

            window.click("copy-logs-btn", cx);
            assert_eq!(window.notifications(cx).len(), 1);
            assert!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .is_some_and(|text| text.contains("App initialized"))
            );
            window.render_frame(cx);
            assert_eq!(window.find(("log-msg", 0usize)).bounds(), first_msg_bounds);

            shell.update(cx, |s, cx| s.switch_page(NavPage::About, window, cx));
            window.render_frame(cx);
            assert_eq!(shell.read(cx).active_page, NavPage::About);
            assert_eq!(shell.read(cx).nav_anim_epoch, 2);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn history_virtualizes_a_full_list_and_scrolls_to_the_last_download(cx: &mut TestAppContext) {
        use ytdownloader_core::history::{DownloadHistory, MAX_HISTORY_ITEMS};

        let history_dir = tempfile::tempdir().unwrap();
        let history_path = history_dir.path().join("history.json");
        let items = (0..MAX_HISTORY_ITEMS)
            .map(|index| {
                let format = if index == 1 { "mp3" } else { "mp4" };
                format!(r#"{{"id":"{index}","title":"Download {index}","format":"{format}"}}"#)
            })
            .collect::<Vec<_>>()
            .join(",");
        std::fs::write(&history_path, format!("[{items}]")).unwrap();
        let history = DownloadHistory::load_from(history_path);
        let last_row = ("hist-item", MAX_HISTORY_ITEMS - 1);
        let (window, shell) = open_shell(cx);
        cx.update_window(window.into(), |_, window, cx| {
            shell.read(cx).state.clone().update(cx, |state, _| {
                state.history = history;
            });
            shell.update(cx, |shell, cx| shell.switch_page(NavPage::History, window, cx));
            window.render_frame(cx);
            let video = window.find(("history-thumbnail", 0usize)).bounds();
            let audio = window.find(("history-thumbnail", 1usize)).bounds();
            assert_eq!(video.size, size(px(96.), px(54.)));
            assert_eq!(audio.size, size(px(54.), px(54.)));
            assert_eq!(video.center().x, audio.center().x);
            assert_eq!(
                window.find(("history-info", 0usize)).bounds().left(),
                window.find(("history-info", 1usize)).bounds().left(),
            );
            let first = window.find(("hist-item", 0usize)).bounds();
            assert!(window.try_find(last_row).is_none());
            window.scroll(
                ("hist-item", 0usize),
                gpui_kit::ScrollDelta::Lines(point(0., -3.)),
                cx,
            );
            let eased_top = window.find(("hist-item", 0usize)).bounds().top();
            assert!(eased_top < first.top() && eased_top > first.top() - px(138.));
            window.scroll(
                "history-list",
                gpui_kit::ScrollDelta::Lines(point(0., -2000.)),
                cx,
            );
        })
        .unwrap();

        for _ in 0..18 {
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.update_window(window.into(), |_, window, cx| {
                window.simulate_next_frame(cx);
                window.render_frame(cx);
            })
            .unwrap();
        }
        cx.update_window(window.into(), |_, window, cx| {
            let last = window.find(last_row).bounds();
            assert!((px(720.)..=px(760.)).contains(&last.bottom()), "{last:?}");
            assert!(window.try_find(("hist-item", 0usize)).is_none());
            window.click(("history-item-options", MAX_HISTORY_ITEMS - 1), cx);
            window.click(0usize, cx);
            assert!(window.has_active_dialog(cx));
            assert!(window.try_find(last_row).is_some());
            window.click("ok", cx);
            assert!(!window.has_active_dialog(cx));
            assert!(window.try_find(last_row).is_none());
            assert!(window.try_find(("hist-item", MAX_HISTORY_ITEMS - 2)).is_some());
        })
        .unwrap();
        cx.executor().advance_clock(Duration::from_millis(300));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("history-options", cx);
            window.render_frame(cx);
            assert!(window.try_find("popup-menu").is_some());
            window.click(3usize, cx);
            assert!(window.has_active_dialog(cx));
            window.click("cancel", cx);
            assert!(!window.has_active_dialog(cx));
            assert_eq!(
                shell.read(cx).state.read(cx).history.items().len(),
                MAX_HISTORY_ITEMS - 1,
            );
        })
        .unwrap();
        cx.executor().advance_clock(Duration::from_millis(300));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("history-options", cx);
            window.render_frame(cx);
            assert!(window.try_find("popup-menu").is_some());
            window.click(3usize, cx);
            window.click("ok", cx);
            assert!(!window.has_active_dialog(cx));
            assert!(shell.read(cx).state.read(cx).history.items().is_empty());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn secondary_views_are_created_on_first_visit_and_retained(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);

        cx.update_window(window.into(), |_, window, cx| {
            let initial = shell.read(cx);
            assert!(initial.search_view.is_none());
            assert!(initial.browser_view.is_none());
            assert!(initial.subscriptions_view.is_none());
            assert!(initial.playlist_view.is_none());
            assert!(initial.logs_view.is_none());
            assert!(initial.about_view.is_none());
            assert!(initial.prefs_view.is_none());
            assert!(initial.history_view.is_none());
            assert!(initial.compressor_view.is_none());

            for page in [
                NavPage::Search,
                NavPage::Browser,
                NavPage::Playlist,
                NavPage::Subscriptions,
                NavPage::Logs,
                NavPage::About,
                NavPage::Preferences,
                NavPage::History,
                NavPage::Compressor,
            ] {
                shell.update(cx, |shell, cx| shell.switch_page(page, window, cx));
                window.render_frame(cx);
            }
            let opened = shell.read(cx);
            assert!(opened.browser_view.is_some());
            assert!(opened.subscriptions_view.is_some());
            let search_id = opened.search_view.as_ref().unwrap().entity_id();
            let playlist_id = opened.playlist_view.as_ref().unwrap().entity_id();
            assert!(opened.logs_view.is_some());
            assert!(opened.about_view.is_some());
            let prefs_id = opened.prefs_view.as_ref().unwrap().entity_id();
            assert!(opened.history_view.is_some());
            assert!(opened.compressor_view.is_some());

            shell.update(cx, |shell, cx| shell.switch_page(NavPage::Preferences, window, cx));
            window.render_frame(cx);
            assert_eq!(shell.read(cx).prefs_view.as_ref().unwrap().entity_id(), prefs_id);
            for page in [NavPage::Search, NavPage::Playlist] {
                shell.update(cx, |shell, cx| shell.switch_page(page, window, cx));
                window.render_frame(cx);
            }
            let reopened = shell.read(cx);
            assert_eq!(reopened.search_view.as_ref().unwrap().entity_id(), search_id);
            assert_eq!(reopened.playlist_view.as_ref().unwrap().entity_id(), playlist_id);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn rtl_and_preferences_localization(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);

        cx.update_window(window.into(), |_, window, cx| {
            shell.update(cx, |s, cx| s.switch_page(NavPage::Preferences, window, cx));
            window.render_frame(cx);
            let ltr_content = window.find("shell-content").bounds();
            let ltr_tab = window.find("prefs-tab-general").bounds();
            assert_eq!(LayoutDirection::global(cx), LayoutDirection::Ltr);

            let state = shell.read(cx).state.clone();
            state.update(cx, |st, cx| {
                st.config.locale = "ar-SA".into();
                st.config.right_to_left = Some(true);
                st.translations = ytdownloader_core::i18n::Translations::load("ar-SA");
                st.sync_layout_direction(cx);
            });
            window.render_frame(cx);

            assert_eq!(LayoutDirection::global(cx), LayoutDirection::Rtl);
            assert_eq!(state.read(cx).translations.t("general"), "عام");
            let rtl_content = window.find("shell-content").bounds();
            let rtl_tab = window.find("prefs-tab-general").bounds();
            // In RTL the sidebar moves to the right edge, shifting shell-content left and tab right.
            assert!(
                rtl_content.left() < ltr_content.left(),
                "expected RTL content to shift left (sidebar on right): ltr={ltr_content:?}, rtl={rtl_content:?}"
            );
            assert!(
                rtl_tab.left() > ltr_tab.left(),
                "expected RTL tab to shift right: ltr={ltr_tab:?}, rtl={rtl_tab:?}"
            );

            state.update(cx, |st, cx| {
                st.config.locale = "en".into();
                st.config.right_to_left = Some(false);
                st.translations = ytdownloader_core::i18n::Translations::load("en");
                st.sync_layout_direction(cx);
            });
            window.render_frame(cx);
            assert_eq!(LayoutDirection::global(cx), LayoutDirection::Ltr);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn initial_window_bounds_respects_maximized_flag(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut cfg = ytdownloader_core::config::AppConfig::default();
            cfg.set_window_bounds(40.0, 50.0, 900.0, 640.0);
            let expected = Bounds::new(point(px(40.0), px(50.0)), size(px(900.0), px(640.0)));
            assert_eq!(initial_window_bounds(&cfg, cx), WindowBounds::Windowed(expected));

            cfg.set_window_maximized(true);
            assert_eq!(initial_window_bounds(&cfg, cx), WindowBounds::Maximized(expected));
        });
    }

    #[gpui_kit::test]
    fn pending_yt_dlp_update_waits_for_the_latest_source(cx: &mut TestAppContext) {
        let (_, shell) = open_shell(cx);
        let (state, permit) = cx.update(|cx| {
            let state = shell.read(cx).state.clone();
            let permit = state.update(cx, |st, cx| {
                st.binaries.yt_dlp = Some("old-test-source-yt-dlp".into());
                cx.emit(AppStateEvent::YtDlpSourceChanged);
                st.ytdlp_update.try_begin().expect("another update holds the slot")
            });
            (state, permit)
        });
        cx.run_until_parked();

        cx.update(|cx| {
            state.update(cx, |st, cx| {
                st.probing_binaries = true;
                cx.emit(AppStateEvent::YtDlpSourceChanged);
                permit.finish(cx);
            });
        });
        cx.run_until_parked();
        cx.update(|cx| {
            state.update(cx, |st, _| {
                assert!(st.logs.snapshot().iter().all(|entry| !entry.message.contains("auto-update")));
                st.binaries.yt_dlp = Some("new-test-source-yt-dlp".into());
                st.probing_binaries = false;
            });
        });

        cx.executor().advance_clock(Duration::from_millis(200));
        cx.run_until_parked();
        let messages = state.read_with(cx, |st, _| {
            st.logs.snapshot().into_iter()
                .filter(|entry| entry.message.contains("auto-update"))
                .map(|entry| entry.message)
                .collect::<Vec<_>>()
        });
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(messages[0].contains("new-test-source-yt-dlp"));
    }

    #[gpui_kit::test]
    fn startup_ytdlp_error_modal_renders_recovery_actions(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);

        cx.update_window(window.into(), |_, window, cx| {
            let state = shell.read(cx).state.clone();
            shell.update(cx, |s, _| s.system_ytdlp = None);
            state.update(cx, |st, _| {
                st.ytdlp_download_progress = None;
                st.ytdlp_download_error = Some("Failed to download yt-dlp: Could not resolve host".into());
            });
            window.render_frame(cx);

            let modal = window.find("ytdlp-error-modal").bounds();
            assert!(modal.right() <= px(1020.) && modal.bottom() <= px(760.));
            assert!(window.try_find("ytdlp-retry-btn").is_some());
            assert!(window.try_find("ytdlp-browse-btn").is_some());
            assert!(window.try_find("ytdlp-system-btn").is_none());

            shell.update(cx, |s, _| s.system_ytdlp = Some(PathBuf::from("yt-dlp")));
            window.render_frame(cx);
            assert!(window.try_find("ytdlp-system-btn").is_some());

            state.update(cx, |st, _| st.ytdlp_download_error = None);
            window.render_frame(cx);
            assert!(window.try_find("ytdlp-error-modal").is_none());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn playlist_mode_highlight_slides_in_right_to_left_layout(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);
        let highlight = |window: &Window| window.find("playlist-mode-highlight").bounds();
        cx.update_window(window.into(), |_, window, cx| {
            let state = shell.read(cx).state.clone();
            state.update(cx, |st, cx| {
                st.config.right_to_left = Some(true);
                st.sync_layout_direction(cx);
            });
            shell.update(cx, |s, cx| s.switch_page(NavPage::Playlist, window, cx));
            window.render_frame(cx);
            let batch = window.find("pl-mode-batch").bounds();
            let selective = window.find("pl-mode-selective").bounds();
            assert!(batch.left() > selective.left());
            assert_eq!(highlight(window), batch);
            window.click("pl-mode-selective", cx);
            window.render_frame(cx);
        })
        .unwrap();

        cx.executor().advance_clock(Duration::from_millis(100));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let batch = window.find("pl-mode-batch").bounds();
            let selective = window.find("pl-mode-selective").bounds();
            assert!(highlight(window).left() < batch.left());
            assert!(highlight(window).left() > selective.left());
        })
        .unwrap();

        cx.executor().advance_clock(Duration::from_millis(120));
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(highlight(window), window.find("pl-mode-selective").bounds());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn playlist_batch_options_and_advanced_panel_render_within_bounds(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);

        cx.update_window(window.into(), |_, window, cx| {
            shell.update(cx, |s, cx| s.switch_page(NavPage::Playlist, window, cx));
            window.render_frame(cx);

            assert!(window.try_find("pl-mode-batch").is_some());
            assert!(window.try_find("pl-mode-selective").is_some());
            assert!(window.try_find("pl-path-pill").is_some());
            assert!(window.try_find("playlist-paste-btn").is_some());
            assert!(window.try_find("pl-batch-options").is_none());

            let pl = shell.read(cx).playlist_view.as_ref().unwrap().clone();
            pl.update(cx, |p, cx| {
                p.load_playlist_url("https://www.youtube.com/playlist?list=WL".into(), cx);
            });
            window.render_frame(cx);

            let card_bounds = window.find("pl-batch-options").bounds();
            assert!(card_bounds.right() <= px(1020.), "batch card overflowed right: {card_bounds:?}");
            assert!(window.try_find("playlist-batch-close").is_some());
            assert!(window.try_find("pl-batch-download").is_some());
            assert!(window.try_find("pl-batch-adv").is_some());
            assert!(window.try_find("pl-batch-advanced-panel").is_none());

            pl.update(cx, |p, cx| p.set_batch_advanced_open_for_test(true, cx));
            window.render_frame(cx);

            let adv_bounds = window.find("pl-batch-advanced-panel").bounds();
            assert!(adv_bounds.right() <= px(1020.), "advanced panel overflowed right: {adv_bounds:?}");
            assert!(window.try_find("pl-dl-thumbs").is_some());
            assert!(window.try_find("pl-save-links").is_some());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn playlist_selective_virtualizes_large_list(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);

        cx.update_window(window.into(), |_, window, cx| {
            shell.update(cx, |s, cx| s.switch_page(NavPage::Playlist, window, cx));
            let entries: Vec<ytdownloader_core::playlist::PlaylistEntry> = (1..=500)
                .map(|i| ytdownloader_core::playlist::PlaylistEntry {
                    index: i,
                    id: format!("id{i}"),
                    title: format!("Playlist Video #{i}"),
                    url: format!("https://www.youtube.com/watch?v=id{i}"),
                    thumbnail: String::new(),
                    duration: 120.0,
                    duration_str: "2:00".into(),
                    channel: "Channel".into(),
                })
                .collect();

            let pl = shell.read(cx).playlist_view.as_ref().unwrap().clone();
            pl.update(cx, |p, cx| {
                p.set_selective_entries_for_test("Large Playlist".into(), entries, cx);
            });
            window.render_frame(cx);

            let container = window.find("sel-list-container").bounds();
            assert!(
                container.right() <= px(1020.) && container.bottom() <= px(760.),
                "selective list container overflowed viewport: {container:?}"
            );
            assert!(window.try_find(("sel-row", 0usize)).is_some());
            assert!(
                window.try_find(("sel-row", 499usize)).is_none(),
                "virtual list should not materialize off-screen tail rows"
            );
            let kind = window.find(("sel-kind", 0usize)).bounds();
            let quality = window.find(("sel-qual", 0usize)).bounds();
            let format = window.find(("sel-fmt", 0usize)).bounds();
            assert_eq!(kind.top(), quality.top());
            assert_eq!(quality.top(), format.top());
            assert!(kind.right() < quality.left() && quality.right() < format.left());
            assert!(format.right() <= window.find(("sel-row", 0usize)).bounds().right());

            window.click(("sel-kind", 0usize), cx);
            for key in ["down", "down", "enter"] {
                window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
                window.render_frame(cx);
            }
            assert!(window.try_find(("sel-aext", 0usize)).is_some());
            assert!(window.try_find(("sel-qual", 0usize)).is_none());
            assert!(window.try_find(("sel-qual", 1usize)).is_some());

            let before = window.find(("sel-row", 2usize)).bounds().top();
            window.scroll(
                "sel-list-container",
                gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-40.))),
                cx,
            );
            assert_eq!(window.find(("sel-row", 2usize)).bounds().top(), before - px(40.));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn completed_download_shows_actions_and_copies_command_from_modal(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);
        cx.update_window(window.into(), |_, window, cx| {
            let home = shell.read(cx).home.clone();
            home.update(cx, |home, cx| {
                home.push_test_download("Sample Video", "", true, cx)
            });

            window.render_frame(cx);
            let channel = window.find(("dl-channel", 9999_u64)).bounds();
            let open_file = window.find(("open-file", 9999_u64)).bounds();
            assert!(open_file.top() >= channel.bottom());
            assert!(window.try_find(("dl-progress", 9999_u64)).is_none());

            window.hover(("dismiss-dl", 9999_u64), cx);
            window.hover(("open-file", 9999_u64), cx);
            window.hover(("cmd-dl", 9999_u64), cx);
            window.click(("cmd-dl", 9999_u64), cx);
            window.render_frame(cx);
            assert!(window.try_find("download-details-text").is_some());
            window.click("download-details-copy", cx);
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("yt-dlp --no-playlist https://example.com/v")
            );

            window.render_frame(cx);
            window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
            window.render_frame(cx);
            assert!(window.try_find("download-details-text").is_some());
        })
        .unwrap();

        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(220));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("download-details-text").is_none());

            window.hover("clear-downloads-btn", cx);
            window.click("clear-downloads-btn", cx);
            window.render_frame(cx);
            assert!(window.try_find(("dl-card", 9999_u64)).is_some());
            assert_eq!(window.find(("open-file", 9999_u64)).disabled(), Some(true));
        })
        .unwrap();

        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(180));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("dl-card", 9999_u64)).is_none());

            shell.read(cx).home.clone().update(cx, |home, cx| {
                home.push_test_download("Sample Video", "", true, cx);
            });
            window.click(("dismiss-dl", 9999_u64), cx);
            window.render_frame(cx);
            assert!(window.try_find(("dl-card", 9999_u64)).is_some());
        })
        .unwrap();

        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(180));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("dl-card", 9999_u64)).is_none());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn dismissing_a_home_download_moves_the_next_card_during_the_animation(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);
        let lower_card = ("dl-card", 9999_u64);
        let original_top = cx
            .update_window(window.into(), |_, window, cx| {
                shell.read(cx).home.clone().update(cx, |home, cx| {
                    home.push_test_download("Lower download", "", true, cx);
                    home.push_test_download("Upper download", "", true, cx);
                });
                window.render_frame(cx);
                let top = window.find(lower_card).bounds().top();
                window.click(("dismiss-dl", 10000_u64), cx);
                top
            })
            .unwrap();

        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(80));
        let halfway_top = cx
            .update_window(window.into(), |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find(("dl-card", 10000_u64)).is_some());
                window.find(lower_card).bounds().top()
            })
            .unwrap();

        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(("dl-card", 10000_u64)).is_none());
            let final_top = window.find(lower_card).bounds().top();
            assert!(final_top < halfway_top && halfway_top < original_top);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn failed_download_shows_error_details_and_queues_retry(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);
        let message = format!(
            "ERROR: Download failed.\n{}\nPath: {}\nEnd of diagnostic output",
            "HTTP Error 403: Forbidden\n".repeat(1_000),
            "x".repeat(2_048),
        );
        cx.update_window(window.into(), |_, window, cx| {
            cx.set_reduce_motion(true);
            shell.read(cx).state.clone().update(cx, |state, _| {
                state.config.max_active_downloads = 1;
            });
            shell.read(cx).home.clone().update(cx, |home, cx| {
                home.push_test_download("Running download", "", false, cx);
                home.push_failed_test_download(&message, cx);
            });

            window.render_frame(cx);
            let id = 10000_u64;
            let channel = window.find(("dl-channel", id)).bounds();
            let details = window.find(("dl-error-details", id)).bounds();
            let retry = window.find(("dl-retry", id)).bounds();
            let terminal = window.find(("cmd-dl", id)).bounds();
            assert!(details.top() >= channel.bottom());
            assert!(retry.right() <= terminal.left());
            assert!(window.try_find(("dl-error-progress", id)).is_some());
            assert!(window.try_find("download-details-text").is_none());

            window.click(("dl-error-details", id), cx);
            window.render_frame(cx);
            let body = window.find("download-details-text").bounds();
            let copy_button = window.find("download-details-copy").bounds();
            assert!(body.size.height <= px(320.));
            assert!(body.bottom() <= copy_button.top());
            assert!(copy_button.bottom() <= window.viewport_size().height);
            assert!(copy_button.right() <= window.viewport_size().width);
            window.click("download-details-copy", cx);
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some(message.as_str())
            );
            window.click("download-details-close", cx);
            window.click(("dl-retry", id), cx);
            window.render_frame(cx);
            assert!(window.try_find(("dl-card", id)).is_some());
            assert!(window.try_find(("dl-error-details", id)).is_none());
            assert!(window.try_find(("dl-retry", id)).is_none());
            assert!(window.try_find(("pause-dl", id)).is_some());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn click_playlist_navigation_and_paste_opens_batch_options(cx: &mut TestAppContext) {
        let (window, _) = open_shell(cx);

        cx.update_window(window.into(), |_, window, cx| {
            for theme in [themes::GLASS_THEME_ID, "acrylic", "mica", "mica-alt"] {
                apply_theme(theme, cx);
                window.render_frame(cx);
                window.click("sidebar-Playlist", cx);
                window.render_frame(cx);
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                    "https://www.youtube.com/playlist?list=WL".into(),
                ));
                window.click("playlist-paste-btn", cx);
                window.render_frame(cx);
                assert!(window.try_find("pl-batch-options").is_some(), "{theme}");
                window.click("playlist-batch-close", cx);
                window.click("sidebar-Home", cx);
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn ctrl_v_pastes_url_on_home_and_playlist_pages(cx: &mut TestAppContext) {
        let (window, shell) = open_shell(cx);

        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ".into(),
            ));
            window.dispatch_keystroke(
                gpui_kit::Keystroke::parse("ctrl-v").unwrap(),
                cx,
            );
            let home = shell.read(cx).home.clone();
            assert_eq!(
                home.read(cx).last_url(),
                "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
            );

            shell.update(cx, |s, cx| s.switch_page(NavPage::Playlist, window, cx));
            window.render_frame(cx);
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                "https://www.youtube.com/playlist?list=WL".into(),
            ));
            window.dispatch_keystroke(
                gpui_kit::Keystroke::parse("ctrl-v").unwrap(),
                cx,
            );
            window.render_frame(cx);
            assert!(window.try_find("pl-batch-options").is_some());
        })
        .unwrap();
    }
}
