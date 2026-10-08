use std::process::ExitCode;

use rune::engine::{EventSink, NoEngine};
use rune::ui::{self, EngineSetup};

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

    match ui::run(engine) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn engine(sink: EventSink) -> EngineSetup {
    #[cfg(feature = "celeris")]
    match rune::engine::celeris::CelerisEngine::new(sink.clone()) {
        Ok(engine) => {
            let surfaces = Some(engine.surfaces());
            return EngineSetup {
                engine: Box::new(engine),
                surfaces,
            };
        }
        Err(e) => log::error!(target: "engine", "Celeris failed to start: {e}"),
    }
    EngineSetup {
        engine: Box::new(NoEngine::new(sink)),
        #[cfg(feature = "celeris")]
        surfaces: None,
    }
}
