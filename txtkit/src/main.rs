// A normal Windows GUI program: no console window. Command-line output (--help, file type
// registration) is attached to the parent console when started from one.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::path::PathBuf;

use txtkit::applog;
use txtkit::core::document::Document;
use txtkit::core::settings::Settings;
use txtkit::paths::AppPaths;

#[cfg(windows)]
fn attach_parent_console() {
    extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    // SAFETY: plain Win32 call without pointers; failure (no parent console) is harmless.
    unsafe {
        AttachConsole(u32::MAX); // ATTACH_PARENT_PROCESS
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

/// Last resort when the program cannot continue: tell the user where the log is.
#[cfg(feature = "gui")]
fn fatal_dialog(text: &str) {
    let log = applog::path().map(|p| p.display().to_string()).unwrap_or_default();
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("txtkit stopped")
        .set_description(format!("{text}\n\nDetails are in the log file:\n{log}"))
        .show();
}

fn main() {
    let cli = txtkit::cli::parse(std::env::args().skip(1), |a| std::path::Path::new(a).exists());
    use txtkit::cli::Action;
    match &cli.action {
        Action::Run => {}
        Action::Help => {
            attach_parent_console();
            println!("{}", txtkit::cli::USAGE);
            return;
        }
        Action::Version => {
            attach_parent_console();
            println!("txtkit {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Action::Error(m) => {
            attach_parent_console();
            eprintln!("{m}\n{}", txtkit::cli::USAGE);
            std::process::exit(2);
        }
        Action::Integrate(item, on) => {
            attach_parent_console();
            if let Err(e) = txtkit::integration::apply(item, *on) {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
        a @ (Action::Register | Action::Unregister) => {
            attach_parent_console();
            let register = *a == Action::Register;
            match txtkit::integration::register(register) {
                Ok(()) if register => println!(
                    "Registered for {}. Choose txtkit under Settings > Default apps (opened) to make it the default.",
                    txtkit::integration::EXTENSIONS.join(" ")
                ),
                Ok(()) => println!("File type registration removed."),
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(1);
                }
            }
            return;
        }
    }
    let restore = cli.restore;
    // Text piped in with `-`: read it all before the window opens (lossy UTF-8).
    let stdin_text = if cli.stdin {
        let mut bytes = Vec::new();
        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut bytes);
        Some(String::from_utf8_lossy(&bytes).into_owned())
    } else {
        None
    };
    let files: Vec<PathBuf> = cli.targets.iter().map(|t| t.path.clone()).collect();

    // Log, settings and hot-exit backups live next to the executable (one-folder deployment).
    let paths = AppPaths::locate();
    applog::init(paths.log_file());
    applog::install_panic_hook(|_| {});
    applog::info(&format!("txtkit {} starting, args: {:?}", env!("CARGO_PKG_VERSION"), std::env::args().skip(1).collect::<Vec<_>>()));
    let (settings, warning) = Settings::load(&paths.config_file());
    if let Some(w) = warning {
        applog::warn(&w);
    }

    // A window is already open: give it the files and leave.
    if settings.single_instance && !cli.new_instance && std::env::var_os("TXTKIT_BENCH").is_none() {
        let targets: Vec<_> = cli.targets.iter().map(|t| txtkit::cli::Target { path: std::path::absolute(&t.path).unwrap_or_else(|_| t.path.clone()), ..t.clone() }).collect();
        match txtkit::instance::forward(&paths.dir, targets, stdin_text.clone(), cli.wait) {
            Ok(true) => {
                applog::info("handed over to the running instance");
                return;
            }
            Ok(false) => {}
            Err(e) => applog::warn(&format!("hand-over failed: {e}")),
        }
    }

    #[cfg(feature = "gui")]
    {
        // TXTKIT_BENCH=1: read-only scroll benchmark on the first file (perf baseline).
        if std::env::var_os("TXTKIT_BENCH").is_some() {
            let Some(path) = files.first() else {
                eprintln!("{}", txtkit::cli::USAGE);
                return;
            };
            let bytes = std::fs::read(path).unwrap_or_else(|e| {
                eprintln!("{}: {e}", path.display());
                std::process::exit(1);
            });
            if let Err(e) = txtkit::ui::viewer::run(path.display().to_string(), Document::from_bytes(&bytes)) {
                eprintln!("gui error: {e}");
                std::process::exit(1);
            }
            return;
        }
        let opts = txtkit::ui::app::Options { single_instance: !cli.new_instance, paths, settings, targets: cli.targets, stdin_text, wait: cli.wait, restore };
        match std::panic::catch_unwind(|| txtkit::ui::app::run(opts)) {
            Ok(Ok(())) => applog::info("exit"),
            Ok(Err(e)) => {
                applog::error(&format!("GUI failed to start or stopped: {e}"));
                fatal_dialog(&format!("The window could not be shown or stopped unexpectedly:\n{e}"));
                std::process::exit(1);
            }
            Err(_) => {
                applog::error("fatal panic outside the frame loop; exiting");
                fatal_dialog("An internal error stopped the program. Unsaved work is restored at the next start.");
                std::process::exit(101);
            }
        }
    }
    #[cfg(not(feature = "gui"))]
    {
        let _ = (restore, &settings, &paths);
        let Some(path) = files.first() else {
            eprintln!("{}", txtkit::cli::USAGE);
            return;
        };
        let bytes = std::fs::read(path).unwrap_or_else(|e| {
            eprintln!("{}: {e}", path.display());
            std::process::exit(1);
        });
        let doc = Document::from_bytes(&bytes);
        println!(
            "{}: {} lines, encoding {} ({:?}), eol {:?}{}",
            path.display(),
            doc.line_count(),
            doc.meta.encoding.name(),
            doc.meta.origin,
            doc.meta.eol,
            if doc.meta.mixed_eol { " (mixed)" } else { "" }
        );
    }
}
