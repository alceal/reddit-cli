use std::fmt;
use std::io::{self, ErrorKind, Write};
use std::process;

/// Like `println!`, but a reader that stops early (`reddit-cli ... | head`)
/// ends the program quietly instead of with a panic.
macro_rules! outln {
    () => { $crate::output::stdout_line(format_args!("")) };
    ($($arg:tt)*) => { $crate::output::stdout_line(format_args!($($arg)*)) };
}

/// Like `eprintln!`, but a closed stderr is ignored instead of a panic.
macro_rules! errln {
    ($($arg:tt)*) => { $crate::output::stderr_line(format_args!($($arg)*)) };
}

pub(crate) use {errln, outln};

pub fn stdout_line(line: fmt::Arguments) {
    if let Err(error) = write_line(&mut io::stdout().lock(), line) {
        if error.kind() == ErrorKind::BrokenPipe {
            process::exit(0);
        }
        errln!("Error: could not write the output: {}", error);
        process::exit(1);
    }
}

pub fn stderr_line(line: fmt::Arguments) {
    // There is nowhere left to report a failure to.
    let _ = write_line(&mut io::stderr().lock(), line);
}

fn write_line(out: &mut impl Write, line: fmt::Arguments) -> io::Result<()> {
    out.write_fmt(line)?;
    out.write_all(b"\n")?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Closed;

    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(ErrorKind::BrokenPipe.into())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_line_ends_with_a_newline() {
        let mut out = Vec::new();
        write_line(&mut out, format_args!("{} {}", "a", 1)).unwrap();
        write_line(&mut out, format_args!("")).unwrap();
        assert_eq!(out, b"a 1\n\n");
    }

    #[test]
    fn a_closed_pipe_is_returned_as_an_error() {
        let error = write_line(&mut Closed, format_args!("a")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::BrokenPipe);
    }
}
