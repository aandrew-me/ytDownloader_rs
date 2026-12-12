//! Keep recently viewed remote thumbnails without retaining an entire playlist.

use std::collections::VecDeque;

use gpui_kit::{App, BorrowAppContext as _, Global, ImageCacheItem, Img, Resource, Window, img};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 48;

struct Entry {
    source: Resource,
    item: ImageCacheItem,
    used: bool,
}

#[derive(Default)]
struct ThumbnailCache {
    // Most recently used first, so all images needed for this draw precede older ones.
    entries: VecDeque<Entry>,
    trim_pending: bool,
}

impl Global for ThumbnailCache {}

pub fn remote_image(url: &str) -> Img {
    let source = Resource::Uri(url.to_owned().into());
    img(move |window: &mut Window, cx: &mut App| {
        cx.update_default_global(|cache: &mut ThumbnailCache, cx| {
            if !cache.trim_pending {
                cache.trim_pending = true;
                cx.defer(|cx| cx.update_global(ThumbnailCache::finish_draw));
            }
            cache.touch(&source, cx).use_image(window)
        })
    })
}

// A page with many visible images can exceed the budget. Recheck even if the
// destination has no thumbnails and would therefore never trigger its own trim.
pub fn finish_page(cx: &mut App) {
    if cx.has_global::<ThumbnailCache>() {
        cx.defer(|cx| {
            cx.update_global(|cache: &mut ThumbnailCache, cx| {
                cache.entries.retain(|entry| entry.item.get().is_some());
                cache.finish_draw(cx);
            });
        });
    }
}

impl ThumbnailCache {
    fn touch(&mut self, source: &Resource, cx: &mut App) -> &ImageCacheItem {
        let item = self
            .entries
            .iter()
            .position(|entry| &entry.source == source)
            .and_then(|index| self.entries.remove(index))
            .map(|entry| entry.item)
            .unwrap_or_else(|| ImageCacheItem::new(source, cx));
        self.entries.push_front(Entry {
            source: source.clone(),
            item,
            used: true,
        });
        &self.entries[0].item
    }

    fn finish_draw(&mut self, cx: &mut App) {
        self.trim_pending = false;
        self.trim_to(MAX_BYTES, cx);
    }

    fn trim_to(&mut self, max_bytes: usize, cx: &mut App) {
        let mut bytes = 0;
        let mut count = 0;
        self.entries.retain_mut(|entry| {
            let used = std::mem::take(&mut entry.used);
            let result = entry.item.get();
            let size = match &result {
                Some(Ok(image)) => (0..image.frame_count())
                    .filter_map(|i| image.as_bytes(i))
                    .map(<[u8]>::len)
                    .sum::<usize>(),
                // A virtual list can briefly skip a row while measuring it. Keep
                // pending loads across draws to avoid restarting the same request.
                Some(Err(_)) | None => 0,
            };
            if used || (count < MAX_ENTRIES && bytes + size <= max_bytes) {
                bytes += size;
                count += 1;
                return true;
            }
            // Dropping the entry releases the decoded frames. Also release GPU tiles.
            if let Some(Ok(image)) = result {
                cx.drop_image(image, None);
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, sync::Arc};

    fn fixture(name: &str) -> Resource {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/images")
            .join(name)
            .into()
    }

    #[gpui_kit::test]
    fn protects_visible_images_then_releases_oldest_pixels(cx: &mut gpui_kit::TestAppContext) {
        let mut cache = ThumbnailCache::default();
        let a = fixture("thumb.png");
        let b = fixture("menu.png");
        cx.update(|cx| {
            cache.touch(&a, cx);
            cache.touch(&b, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            // Both are visible, even a zero-byte budget must not evict them.
            cache.trim_to(0, cx);
            assert_eq!(cache.entries.len(), 2);
            let old = Arc::downgrade(&cache.entries[0].item.get().unwrap().unwrap());
            let image = cache.touch(&a, cx).get().unwrap().unwrap();
            let bytes = image.as_bytes(0).unwrap().len();
            cache.trim_to(bytes, cx);
            assert_eq!(cache.entries.len(), 1);
            assert_eq!(cache.entries[0].source, a);
            assert!(old.upgrade().is_none());
            cache.trim_to(bytes - 1, cx);
            assert!(cache.entries.is_empty());
        });
    }

    #[gpui_kit::test]
    fn bounds_pending_entries_without_restarting_recent_loads(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            let mut cache = ThumbnailCache::default();
            for i in 0..=MAX_ENTRIES {
                cache.touch(&fixture(&format!("missing-{i}")), cx);
                cache.finish_draw(cx);
            }
            assert_eq!(cache.entries.len(), MAX_ENTRIES);
            assert_eq!(cache.entries.back().unwrap().source, fixture("missing-1"));
            cache.touch(&fixture("missing-1"), cx);
            assert_eq!(cache.entries.len(), MAX_ENTRIES);
            assert_eq!(cache.entries[0].source, fixture("missing-1"));
        });
    }
}
