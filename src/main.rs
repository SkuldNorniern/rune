use std::process::ExitCode;

use rune::browser::DEFAULT_PROFILE;
use rune::engine::NoEngine;
use rune::ui::{self, EngineHost, EngineSetup, Startup};

fn main() -> ExitCode {
    if let Err(e) = aurea::logger::init(log::LevelFilter::Info) {
        eprintln!("logger: {e}");
    }
    #[cfg(feature = "celeris")]
    if rustls::crypto::ring::default_provider()
        .install_default()
        .is_err()
    {
        eprintln!("Failed to install the TLS crypto provider");
        return ExitCode::FAILURE;
    }

    match ui::run(engine, startup()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The last session, a URL from the command line, and a writer for the
/// profile's metadata database. Without a writable profile folder the
/// browser still runs; it just does not save.
fn startup() -> Startup {
    let open = std::env::args().nth(1);
    let db = rune::paths::metadata_db(DEFAULT_PROFILE);
    if let Some(dir) = db.parent()
        && let Err(e) = std::fs::create_dir_all(dir)
    {
        log::error!(target: "storage", "cannot create {}: {e}", dir.display());
        return Startup {
            open,
            ..Startup::default()
        };
    }
    let session = rune::storage::load(&db);
    let writer = rune::storage::SessionWriter::spawn(db)
        .map_err(|e| log::error!(target: "storage", "session writer: {e}"))
        .ok();
    Startup {
        session,
        open,
        writer,
    }
}

/// The platform WebView by default; `RUNE_ENGINE=celeris` picks Celeris.
fn engine(host: EngineHost) -> EngineSetup {
    let wanted = std::env::var("RUNE_ENGINE").unwrap_or_default();

    #[cfg(feature = "celeris")]
    if wanted == "celeris" || !cfg!(feature = "system") {
        match rune::engine::celeris::CelerisEngine::new(host.sink.clone()) {
            Ok(engine) => {
                let surfaces = Some(engine.surfaces());
                return EngineSetup {
                    engine: Box::new(engine),
                    surfaces,
                };
            }
            Err(e) => log::error!(target: "engine", "Celeris failed to start: {e}"),
        }
    }

    #[cfg(feature = "system")]
    if wanted != "celeris" {
        let engine = rune::engine::system::SystemEngine::new(
            host.window.clone(),
            host.sink.clone(),
            host.profile,
        );
        return EngineSetup {
            engine: Box::new(engine),
            #[cfg(feature = "celeris")]
            surfaces: None,
        };
    }

    let _ = wanted;
    EngineSetup {
        engine: Box::new(NoEngine::new(host.sink)),
        #[cfg(feature = "celeris")]
        surfaces: None,
    }
}
