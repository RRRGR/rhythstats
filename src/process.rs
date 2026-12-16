//! Bounded stdout/stderr capture for optional platform tools.
use std::{
    io::{self, Read},
    process::{Command, Output, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

const MAX_OUTPUT: u64 = 16 * 1024 * 1024;

fn timed_out() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "external command timed out")
}

fn read_pipe(pipe: impl Read + Send + 'static) -> Receiver<io::Result<Vec<u8>>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = (|| {
            let mut bytes = Vec::new();
            pipe.take(MAX_OUTPUT + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > MAX_OUTPUT {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "external command output too large"));
            }
            Ok(bytes)
        })();
        let _ = sender.send(result);
    });
    receiver
}

pub(crate) trait CommandTimeout {
    fn output_with_timeout(&mut self, timeout: Duration) -> io::Result<Output>;
}

impl CommandTimeout for Command {
    fn output_with_timeout(&mut self, timeout: Duration) -> io::Result<Output> {
        let deadline = Instant::now() + timeout;
        let mut child = self.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
        // Both pipes must be drained concurrently to avoid blocking a child on a full pipe.
        let stdout = read_pipe(child.stdout.take().expect("piped stdout"));
        let stderr = read_pipe(child.stderr.take().expect("piped stderr"));
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                result => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(result.err().unwrap_or_else(timed_out));
                }
            }
        };
        let read = |receiver: Receiver<io::Result<Vec<u8>>>| {
            receiver.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|error| match error {
                    mpsc::RecvTimeoutError::Timeout => timed_out(),
                    mpsc::RecvTimeoutError::Disconnected => io::Error::new(io::ErrorKind::BrokenPipe, "external command reader exited"),
                })?
        };
        Ok(Output { status, stdout: read(stdout)?, stderr: read(stderr)? })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn collects_both_streams() {
        let output = Command::new("sh")
            .args(["-c", "printf output; printf error >&2"])
            .output_with_timeout(Duration::from_secs(2))
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"output");
        assert_eq!(output.stderr, b"error");
    }

    #[test]
    fn terminates_a_stalled_command() {
        let result = Command::new("sh")
            .args(["-c", "exec sleep 5"])
            .output_with_timeout(Duration::from_millis(100));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}
