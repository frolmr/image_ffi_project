//! Command-line interface definition.

use std::path::PathBuf;

use clap::Parser;

#[derive(Debug, Parser)]
#[command(
    name = "image_processor",
    version,
    about = "Load an image, apply a dynamic plugin, save the result as PNG",
    arg_required_else_help = true
)]
pub struct Cli {
    #[arg(long, value_name = "FILE")]
    pub input: PathBuf,

    #[arg(long, value_name = "FILE")]
    pub output: PathBuf,

    #[arg(long, value_name = "NAME")]
    pub plugin: String,

    #[arg(long, value_name = "FILE")]
    pub params: PathBuf,

    #[arg(long, value_name = "DIR", default_value = "target/debug")]
    pub plugin_path: PathBuf,
}
