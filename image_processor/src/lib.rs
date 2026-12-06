//! Host application library: image loading, plugin dispatch, and saving.
//!
//! The binary in `main.rs` only parses arguments; all pipeline logic lives
//! here so it can be tested independently from the CLI.

pub mod cli;
pub mod error;
pub mod image_io;
pub mod plugin_loader;

use std::ffi::CString;
use std::fs;
use std::path::Path;

use cli::Cli;
use error::{AppError, Result};

/// Runs the complete pipeline: load image -> call plugin -> save PNG.
pub fn run(cli: &Cli) -> Result<()> {
    if !cli.input.is_file() {
        return Err(AppError::InputNotFound {
            path: cli.input.clone(),
        });
    }

    let params = read_parameter_file(&cli.params)?;
    let params_c = CString::new(params).map_err(|_| AppError::ParamsNul)?;

    let plugin_path = plugin_loader::resolve_plugin_path(&cli.plugin_path, &cli.plugin)?;
    log::info!("loading plugin from {}", plugin_path.display());
    let plugin = plugin_loader::Plugin::load(&plugin_path)?;

    log::info!("loading image {}", cli.input.display());
    let mut image = image_io::load_image(&cli.input)?;
    log::info!(
        "applying plugin `{}` to a {}x{} image",
        cli.plugin,
        image.width,
        image.height
    );

    plugin.process_image(image.width, image.height, &mut image.pixels, &params_c)?;

    log::info!("saving PNG to {}", cli.output.display());
    image_io::save_png(&cli.output, image.width, image.height, image.pixels)?;

    Ok(())
}

fn read_parameter_file(path: &Path) -> Result<String> {
    if !path.is_file() {
        return Err(AppError::ParamsNotFound {
            path: path.to_path_buf(),
        });
    }

    fs::read_to_string(path).map_err(|source| AppError::ParamsRead {
        path: path.to_path_buf(),
        source,
    })
}
