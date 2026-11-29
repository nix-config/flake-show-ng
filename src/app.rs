use crate::cli::{Cli, Mode};
use crate::error::Error;
use crate::{flake, nur};

pub fn run(cli: Cli) -> Result<String, Error> {
    let flake_dir = cli.flake.clone();
    match cli.into_mode() {
        Mode::Tree(filters) => flake::run(filters, &flake_dir),
        Mode::Nur => nur::run(&flake_dir),
    }
}
