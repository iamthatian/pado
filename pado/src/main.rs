mod commands;

use std::env;
use std::io::{self, Write};
use std::process::ExitCode;

use clap::{CommandFactory, Parser};
use clap_complete::CompleteEnv;

use commands::{Cli, Run, SilentExit};

pub fn main() -> ExitCode {
    unsafe { env::remove_var("RUST_LIB_BACKTRACE") };
    unsafe { env::remove_var("RUST_BACKTRACE") };

    CompleteEnv::with_factory(Cli::command).complete();

    match Cli::parse().run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            if let Some(silent) = e.downcast_ref::<SilentExit>() {
                return ExitCode::from((silent.0 & 0xff) as u8);
            }
            _ = writeln!(io::stderr(), "pado: {e:?}");
            ExitCode::FAILURE
        }
    }
}
