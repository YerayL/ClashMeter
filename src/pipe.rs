//! One bounded, read-only HTTP exchange over a local Mihomo named pipe.
use crate::{capture::Failure, pipe_http};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_PIPE_NOT_CONNECTED},
    Storage::FileSystem::{ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, SECURITY_IDENTIFICATION},
    System::IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED},
};

#[derive(Debug)]
pub struct LocalPipe(String);

impl LocalPipe {
    pub fn parse(path: &str) -> Option<Self> {
        let name = path.strip_prefix(r"\\.\pipe\")?;
        // Only a local pipe with a single component. In particular never open
        // UNC paths, files, devices, or alternate Windows path namespaces.
        if name.is_empty()
            || path.len() > 256
            || name == "."
            || name == ".."
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return None;
        }
        Some(Self(path.to_owned()))
    }

    // In Clash Verge Rev 2.6.0, the Windows service overrides the sidecar
    // pipe in the runtime YAML via -ext-ctl-pipe. Both use the same owner key.
    // Only derive its exact counterpart. Never enumerate pipes or other users.
    fn service_path(&self) -> Option<String> {
        let owner = self
            .0
            .strip_prefix(r"\\.\pipe\verge-mihomo-sidecar-release-")?;
        if owner.len() != 64 || !owner.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(format!(r"\\.\pipe\verge-mihomo-production-{owner}"))
    }

    pub fn get(&mut self, path: &str) -> Result<Vec<u8>, Failure> {
        if !matches!(path, "/proxies" | "/connections") {
            return Err(Failure::Invalid);
        }
        let start = Instant::now();
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .custom_flags(FILE_FLAG_OVERLAPPED);
        let file = loop {
            match options.open(&self.0) {
                Ok(file) => break file,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    // Stick with the selected pipe until the config changes
                    // or Capture drops this client after a disconnect.
                    self.0 = self.service_path().ok_or(Failure::PipeOffline)?;
                }
                Err(e)
                    if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                        && start.elapsed() < Duration::from_millis(150) =>
                {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                    return Err(Failure::PipeDenied)
                }
                Err(_) => return Err(Failure::PipeOffline),
            }
        };
        let mut stream = Stream {
            file,
            deadline: start + Duration::from_secs(2),
        };
        // Mihomo uses the pipe ACL for access control. Never send the TCP secret.
        let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nAccept: application/json\r\nConnection: close\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .map_err(|_| Failure::PipeOffline)?;
        pipe_http::read_response(stream).map_err(|error| match error {
            Failure::Offline => Failure::PipeOffline,
            other => other,
        })
    }
}

struct Stream {
    file: File,
    deadline: Instant,
}

impl Stream {
    // This handle is private and has only one operation outstanding at a time.
    // The file handle itself signals completion when hEvent is null.
    fn transfer(&self, submit: impl FnOnce(*mut u32, *mut OVERLAPPED) -> i32) -> io::Result<usize> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let handle = self.file.as_raw_handle();
        let mut count = 0;
        let mut op: OVERLAPPED = unsafe { std::mem::zeroed() };
        let ptr = &raw mut op;
        if submit(&mut count, ptr) != 0 {
            return Ok(count as usize);
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            return Err(err);
        }
        let timeout = remaining.as_millis().max(1) as u32;
        unsafe {
            if GetOverlappedResultEx(handle, ptr, &mut count, timeout, 0) == 0 {
                let err = io::Error::last_os_error();
                // A timeout does not cancel the operation. Drain it before
                // releasing the caller's buffer or stack-allocated OVERLAPPED.
                CancelIoEx(handle, ptr);
                GetOverlappedResult(handle, ptr, &mut count, 1);
                return Err(err);
            }
        }
        Ok(count as usize)
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let handle = self.file.as_raw_handle();
        let result = self.transfer(|count, op| unsafe {
            ReadFile(
                handle,
                buf.as_mut_ptr(),
                buf.len().min(u32::MAX as usize) as u32,
                count,
                op,
            )
        });
        match result {
            Err(e)
                if matches!(
                    e.raw_os_error().map(|n| n as u32),
                    Some(ERROR_BROKEN_PIPE | ERROR_PIPE_NOT_CONNECTED)
                ) =>
            {
                Ok(0)
            }
            other => other,
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let handle = self.file.as_raw_handle();
        self.transfer(|count, op| unsafe {
            WriteFile(
                handle,
                buf.as_ptr(),
                buf.len().min(u32::MAX as usize) as u32,
                count,
                op,
            )
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_only_local_pipe_names_and_read_endpoints() {
        for path in [
            r"\\server\pipe\mihomo",
            r"C:\test",
            r"\\.\pipe\",
            r"\\.\pipe\..",
            r"\\.\pipe\a\b",
            r"\\.\pipe\test/evil",
            r"\\?\pipe\foo",
            "\\\\.\\pipe\\bad\0name",
        ] {
            assert!(LocalPipe::parse(path).is_none(), "{path:?}");
        }
        let mut pipe = LocalPipe::parse(r"\\.\pipe\verge-mihomo-sidecar-release-b26d").unwrap();
        assert_eq!(pipe.get("/configs"), Err(Failure::Invalid));
    }

    #[test]
    fn service_override_is_scoped_to_the_configured_owner() {
        let key = "0123456789abcdef".repeat(4);
        let path = format!(r"\\.\pipe\verge-mihomo-sidecar-release-{key}");
        let service = format!(r"\\.\pipe\verge-mihomo-production-{key}");
        assert_eq!(
            LocalPipe::parse(&path).unwrap().service_path().as_deref(),
            Some(service.as_str())
        );
        for other in [
            &service,
            &path.replace(&key, "abc"),
            &path.replace("release", "dev"),
            &path.replace(&key, &"g".repeat(64)),
        ] {
            assert!(LocalPipe::parse(other).unwrap().service_path().is_none());
        }
    }
}
