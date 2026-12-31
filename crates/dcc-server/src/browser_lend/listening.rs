//! The ports a task's own servers listen on, on this machine: a page often
//! calls another of them (its API), which must answer on the same port on
//! the person's computer too. A server is the task's when it runs inside its
//! folder.

use std::path::Path;

/// Debuggers of Node and Chrome: no page calls them.
const DEBUGGERS: std::ops::RangeInclusive<u16> = 9222..=9239;

/// `/proc/net/tcp`'s listening sockets: inode and port.
#[cfg(any(target_os = "linux", test))]
fn listening(table: &str) -> Vec<(u64, u16)> {
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let local = fields.nth(1)?;
            // `0A`: LISTEN.
            if fields.nth(1)? != "0A" {
                return None;
            }
            let port = u16::from_str_radix(local.rsplit_once(':')?.1, 16).ok()?;
            Some((fields.nth(5)?.parse().ok()?, port))
        })
        .collect()
}

/// The ports the servers inside `root` listen on. Blocking.
#[cfg(target_os = "linux")]
pub fn ports_in(root: &Path) -> Vec<u16> {
    let sockets: std::collections::HashMap<u64, u16> = ["/proc/net/tcp", "/proc/net/tcp6"]
        .iter()
        .filter_map(|table| std::fs::read_to_string(table).ok())
        .flat_map(|table| listening(&table))
        .collect();
    let mut ports = std::collections::BTreeSet::new();
    for process in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let inside = std::fs::read_link(process.path().join("cwd"))
            .is_ok_and(|folder| folder.starts_with(root));
        if !inside {
            continue;
        }
        let open = std::fs::read_dir(process.path().join("fd"));
        for file in open.into_iter().flatten().flatten() {
            let port = std::fs::read_link(file.path())
                .ok()
                .and_then(|target| {
                    let inode = target.to_str()?.strip_prefix("socket:[")?;
                    inode.strip_suffix(']')?.parse::<u64>().ok()
                })
                .and_then(|inode| sockets.get(&inode).copied());
            ports.extend(port.filter(|port| page_may_call(*port)));
        }
    }
    ports.into_iter().collect()
}

#[cfg(not(target_os = "linux"))]
pub fn ports_in(_: &Path) -> Vec<u16> {
    Vec::new()
}

/// Whether a page has a reason to call it.
pub fn page_may_call(port: u16) -> bool {
    port >= 1024 && !DEBUGGERS.contains(&port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listening_sockets_are_read_with_their_ports() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:0BB8 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 91234 1 0000000000000000 100 0 0 10 0\n   1: 0100007F:0BB8 0100007F:D431 01 00000000:00000000 00:00000000 00000000  1000        0 91240 1 0000000000000000 20 4 30 10 -1\n";
        assert_eq!(listening(table), [(91234, 3000)]);
        assert!(page_may_call(4000));
        assert!(!page_may_call(9229));
        assert!(!page_may_call(22));
    }
}
