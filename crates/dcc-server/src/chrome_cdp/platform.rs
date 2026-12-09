//! What differs per system when finding a browser's DevTools endpoint: the
//! process's real argv and its loopback listening ports. macOS reads argv
//! with `KERN_PROCARGS2` and ports with `lsof`; Linux reads `/proc`.

/// The process's argv (the executable's arguments, not `ps` text).
pub fn process_args(pid: i32) -> Result<Vec<String>, String> {
    imp::process_args(pid)
}

/// The process's executable file.
pub fn executable(pid: i32) -> Option<std::path::PathBuf> {
    imp::executable(pid)
}

/// TCP ports `pid` itself listens on at a loopback address.
pub fn loopback_listen_ports(pid: i32) -> Result<Vec<u16>, String> {
    imp::loopback_listen_ports(pid)
}

#[cfg(target_os = "macos")]
mod imp {
    pub fn executable(pid: i32) -> Option<std::path::PathBuf> {
        let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: the buffer is as long as proc_pidpath is told.
        let length =
            unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
        if length <= 0 {
            return None;
        }
        buffer.truncate(length as usize);
        String::from_utf8(buffer).ok().map(std::path::PathBuf::from)
    }

    pub fn process_args(pid: i32) -> Result<Vec<String>, String> {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size: libc::size_t = 0;
        // SAFETY: sysctl with a null buffer only reports the needed size.
        let sized = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                std::ptr::null_mut(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if sized != 0 || size == 0 {
            return Err(format!("argv of {pid} unavailable"));
        }
        let mut buffer = vec![0u8; size];
        // SAFETY: the buffer is `size` bytes long, as sysctl was told.
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                buffer.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        if read != 0 {
            return Err(format!("argv of {pid} unavailable"));
        }
        buffer.truncate(size);
        super::parse_procargs2(&buffer).ok_or_else(|| format!("argv of {pid} unreadable"))
    }

    pub fn loopback_listen_ports(pid: i32) -> Result<Vec<u16>, String> {
        let output = std::process::Command::new("/usr/sbin/lsof")
            .args([
                "-a",
                "-n",
                "-P",
                "-p",
                &pid.to_string(),
                "-iTCP",
                "-sTCP:LISTEN",
                "-Fn",
            ])
            .output()
            .map_err(|error| format!("lsof: {error}"))?;
        // lsof exits 1 when the process has no such socket.
        Ok(super::parse_lsof_names(&String::from_utf8_lossy(
            &output.stdout,
        )))
    }
}

#[cfg(target_os = "linux")]
mod imp {
    pub fn executable(pid: i32) -> Option<std::path::PathBuf> {
        std::fs::read_link(format!("/proc/{pid}/exe")).ok()
    }

    pub fn process_args(pid: i32) -> Result<Vec<String>, String> {
        let raw =
            std::fs::read(format!("/proc/{pid}/cmdline")).map_err(|error| error.to_string())?;
        Ok(raw
            .split(|byte| *byte == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect())
    }

    pub fn loopback_listen_ports(pid: i32) -> Result<Vec<u16>, String> {
        let mut inodes = std::collections::HashSet::new();
        let fds =
            std::fs::read_dir(format!("/proc/{pid}/fd")).map_err(|error| error.to_string())?;
        for fd in fds.flatten() {
            if let Ok(link) = std::fs::read_link(fd.path()) {
                let link = link.to_string_lossy();
                if let Some(inode) = link
                    .strip_prefix("socket:[")
                    .and_then(|rest| rest.strip_suffix(']'))
                {
                    inodes.insert(inode.to_string());
                }
            }
        }
        let mut ports = Vec::new();
        for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
            if let Ok(text) = std::fs::read_to_string(table) {
                ports.extend(super::parse_proc_net_tcp(&text, &inodes));
            }
        }
        ports.sort_unstable();
        ports.dedup();
        Ok(ports)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod imp {
    pub fn executable(_pid: i32) -> Option<std::path::PathBuf> {
        None
    }

    pub fn process_args(_pid: i32) -> Result<Vec<String>, String> {
        Err("browser control is not available on this system".into())
    }

    pub fn loopback_listen_ports(_pid: i32) -> Result<Vec<u16>, String> {
        Err("browser control is not available on this system".into())
    }
}

/// `KERN_PROCARGS2`: a native-endian argc, the executable path, NUL padding,
/// then argc NUL-terminated arguments.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_procargs2(buffer: &[u8]) -> Option<Vec<String>> {
    let argc = i32::from_ne_bytes(buffer.get(..4)?.try_into().ok()?);
    let argc = usize::try_from(argc).ok()?;
    let mut rest = &buffer[4..];
    let path_end = rest.iter().position(|byte| *byte == 0)?;
    rest = &rest[path_end..];
    let start = rest.iter().position(|byte| *byte != 0)?;
    rest = &rest[start..];
    let args: Vec<String> = rest
        .split(|byte| *byte == 0)
        .take(argc)
        .map(|arg| String::from_utf8_lossy(arg).into_owned())
        .collect();
    (args.len() == argc).then_some(args)
}

/// `lsof -Fn` name lines (`n127.0.0.1:9222`): loopback listeners only.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_lsof_names(text: &str) -> Vec<u16> {
    let mut ports: Vec<u16> = text
        .lines()
        .filter_map(|line| line.strip_prefix('n'))
        .filter_map(|name| {
            let (host, port) = name.rsplit_once(':')?;
            matches!(host, "127.0.0.1" | "[::1]" | "localhost").then(|| port.parse().ok())?
        })
        .collect();
    ports.sort_unstable();
    ports.dedup();
    ports
}

/// `/proc/net/tcp{,6}` rows in LISTEN (`0A`) at a loopback address whose
/// socket inode the process holds.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_proc_net_tcp(text: &str, inodes: &std::collections::HashSet<String>) -> Vec<u16> {
    const LOOPBACK_V4: &str = "0100007F";
    const LOOPBACK_V6: &str = "00000000000000000000000001000000";
    text.lines()
        .skip(1)
        .filter_map(|row| {
            let fields: Vec<&str> = row.split_whitespace().collect();
            let (local, state, inode) = (fields.get(1)?, fields.get(3)?, fields.get(9)?);
            let (address, port) = local.split_once(':')?;
            let loopback = address == LOOPBACK_V4 || address == LOOPBACK_V6;
            (loopback && *state == "0A" && inodes.contains(*inode))
                .then(|| u16::from_str_radix(port, 16).ok())?
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procargs2_skips_the_path_and_its_padding() {
        let mut buffer = 2i32.to_ne_bytes().to_vec();
        buffer.extend_from_slice(
            b"/Applications/Chrome\0\0\0\0chrome\0--user-data-dir=/tmp/p\0KEY=env\0",
        );
        assert_eq!(
            parse_procargs2(&buffer).unwrap(),
            vec!["chrome".to_string(), "--user-data-dir=/tmp/p".to_string()]
        );
        assert_eq!(parse_procargs2(&[1, 0]), None);
    }

    #[test]
    fn only_loopback_listeners_count() {
        let text = "p30815\nf160\nn127.0.0.1:9222\nf161\nn*:5000\nn[::1]:9333\nn10.0.0.2:7000\n";
        assert_eq!(parse_lsof_names(text), vec![9222, 9333]);
    }

    #[test]
    fn proc_net_tcp_keeps_this_process_loopback_listeners() {
        let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
   0: 0100007F:2406 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 111 1\n\
   1: 00000000:1388 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 222 1\n\
   2: 0100007F:2407 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 333 1\n\
   3: 0100007F:2408 0100007F:9999 01 00000000:00000000 00:00000000 00000000  1000        0 111 1\n";
        let inodes = ["111", "222"]
            .iter()
            .map(|inode| inode.to_string())
            .collect();
        assert_eq!(parse_proc_net_tcp(text, &inodes), vec![9222]);
    }
}
