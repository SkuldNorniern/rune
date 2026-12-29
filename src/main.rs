use std::process::ExitCode;

use std::rc::Rc;
#[cfg(feature = "celeris")]
use std::sync::Arc;

use rune::engine::NoEngine;
use rune::ui::{self, EngineHost, EngineSetup};

#[global_allocator]
static ALLOCATOR: rune::memory::Allocator = rune::memory::Allocator;

fn main() -> ExitCode {
    let initial_url = std::env::args().nth(1);
    match initial_url.as_deref() {
        Some("--help" | "-h") => {
            println!(
                "Rune — A native desktop web browser / 네이티브 데스크톱 웹 브라우저\n\
                 Usage / 사용법: rune [URL]\n\n\
                 Options / 옵션:\n\
                   -h, --help     Show help / 도움말 표시\n\
                   -V, --version  Show version / 버전 표시"
            );
            return ExitCode::SUCCESS;
        }
        Some("--version" | "-V") => {
            println!("rune {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    if let Err(e) = aurea::logger::init(log::LevelFilter::Info) {
        eprintln!("logger: {e}");
    }
    #[cfg(feature = "celeris")]
    celeris::set_product("Rune", env!("CARGO_PKG_VERSION"));
    #[cfg(feature = "celeris")]
    if rustls::crypto::ring::default_provider()
        .install_default()
        .is_err()
    {
        eprintln!("Failed to install the TLS crypto provider");
        return ExitCode::FAILURE;
    }

    match ui::run(Rc::new(engine), initial_url) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Celeris, with Liora for scripts, in every window.
fn engine(host: EngineHost) -> EngineSetup {
    #[cfg(feature = "celeris")]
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

    EngineSetup {
        engine: Box::new(NoEngine::new(host.sink)),
        #[cfg(feature = "celeris")]
        surfaces: None,
    }
}
