//! Duplex, cancellable pipe I/O. Limits cover writing stdin and draining output,
//! including when the executable exits but another process still has a pipe.
use crate::{check_cancel, Result};
use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::process::{Child, ExitStatus};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        // Reap on setup errors, output limit, timeout, cancellation and unwind.
        // If try_wait already collected the child, kill is a no-op.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn nonblocking(fd: impl AsFd) -> Result<()> {
    fcntl_setfl(&fd, fcntl_getfl(&fd)? | OFlags::NONBLOCK)?;
    Ok(())
}

fn count(result: io::Result<usize>) -> io::Result<usize> {
    match result {
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
            ) =>
        {
            Ok(0)
        }
        other => other,
    }
}

pub(super) fn collect(
    child: Child,
    mut input: &[u8],
    cancel: &AtomicBool,
    deadline: Instant,
    mut output: impl FnMut(&[u8]) -> Result<()>,
    mut errors: impl FnMut(&[u8]) -> Result<()>,
) -> Result<ExitStatus> {
    let mut child = Running(child);
    let mut stdin = child.0.stdin.take();
    if let Some(fd) = &stdin {
        nonblocking(fd)?;
    }
    let mut stdout = child.0.stdout.take().ok_or("missing_stdout")?;
    nonblocking(&stdout)?;
    let mut stderr = child.0.stderr.take();
    if let Some(fd) = &stderr {
        nonblocking(fd)?;
    }
    let mut buffer = [0; 16384];
    loop {
        check_cancel(cancel)?;
        if Instant::now() >= deadline {
            return Err("timeout".into());
        }
        let status = child.0.try_wait()?;
        let mut progress = 0;
        if !input.is_empty() {
            let n = count(stdin.as_mut().ok_or("missing_stdin")?.write(input))?;
            input = &input[n..];
            progress += n;
        }
        if input.is_empty() {
            stdin = None;
        }
        let n = count(stdout.read(&mut buffer))?;
        if n > 0 {
            output(&buffer[..n])?;
            progress += n;
        }
        if let Some(pipe) = &mut stderr {
            let n = count(pipe.read(&mut buffer))?;
            if n > 0 {
                errors(&buffer[..n])?;
                progress += n;
            }
        }
        if progress == 0 {
            if let Some(exit) = status {
                if !input.is_empty() {
                    return Err("incomplete_input".into());
                }
                return Ok(exit);
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn large_duplex_transfer_and_blocked_stdin_have_a_deadline() {
        let dir = tempfile::tempdir().unwrap();
        let input = vec![b'x'; 1024 * 1024];
        let cancel = AtomicBool::new(false);
        for blocked in [false, true] {
            let mut cmd = if blocked {
                let mut sleep = Command::new("/usr/bin/sleep");
                sleep.arg("2");
                sleep
            } else {
                Command::new("/usr/bin/cat")
            };
            let child = cmd
                .current_dir(dir.path())
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let start = Instant::now();
            let limit = Duration::from_millis(if blocked { 60 } else { 4000 });
            let mut out = Vec::new();
            let result = collect(
                child,
                &input,
                &cancel,
                start + limit,
                |part| {
                    out.extend_from_slice(part);
                    Ok(())
                },
                |_| unreachable!(),
            );
            if blocked {
                assert_eq!(result.unwrap_err().to_string(), "timeout");
                assert!(start.elapsed() < Duration::from_secs(1));
            } else {
                assert!(result.unwrap().success());
                assert_eq!(out, input);
            }
        }
    }
}
