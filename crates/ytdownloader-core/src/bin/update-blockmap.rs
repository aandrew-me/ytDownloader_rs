use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [package, output] = args.as_slice() else {
        eprintln!("Usage: update-blockmap <package> <output>");
        return ExitCode::FAILURE;
    };
    if let Err(error) = ytdownloader_core::updater::write_block_map(Path::new(package), Path::new(output)) {
        eprintln!("Could not generate update block map: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
