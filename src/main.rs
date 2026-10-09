use std::process::ExitCode;

use std::rc::Rc;
#[cfg(feature = "celeris")]
use std::sync::Arc;

use rune::engine::NoEngine;
use rune::ui::{self, EngineHost, EngineSetup};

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

    match ui::run(Rc::new(engine), std::env::args().nth(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The platform WebView by default; `RUNE_ENGINE=celeris` picks Celeris,
/// and a Celeris test window always gets Celeris.
fn engine(host: EngineHost) -> EngineSetup {
    let wanted = if host.kind == ui::WindowKind::EngineTest {
        "celeris".to_string()
    } else {
        std::env::var("RUNE_ENGINE").unwrap_or_default()
    };

    #[cfg(feature = "celeris")]
    if wanted == "celeris" || !cfg!(feature = "system") {
        match rune::engine::celeris::CelerisEngine::new(
            host.sink.clone(),
            Arc::new(rune::engine::celeris::AureaMeasure::new(
                ui::page_font_family(),
            )),
        ) {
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
        let engine =
            rune::engine::system::SystemEngine::new(host.window.clone(), host.sink.clone());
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
