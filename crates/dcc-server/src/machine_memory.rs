//! Whose memory it is, for `crate::machine_health`: the processes DCC started
//! (its agents, their servers and tests), what each really holds, and how much
//! the kernel has written to swap.

use std::collections::{HashMap, HashSet};

/// A process as the ownership reads it.
#[derive(Clone, Copy, Debug)]
pub struct Kin {
    pub pid: u32,
    pub parent: Option<u32>,
    /// Runs in a task's folder.
    pub in_task: bool,
}

/// DCC's own processes, everything below them, and what a task left behind
/// (its parent gone) with everything below it. A program the person opened
/// in a task's folder is not DCC's.
pub fn started_by_dcc(own: &[u32], processes: &[Kin]) -> HashSet<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for process in processes {
        if let Some(parent) = process.parent {
            children.entry(parent).or_default().push(process.pid);
        }
    }
    let orphan = |process: &&Kin| process.in_task && matches!(process.parent, None | Some(1));
    let mut next: Vec<u32> = processes
        .iter()
        .filter(|process| own.contains(&process.pid))
        .chain(processes.iter().filter(orphan))
        .map(|process| process.pid)
        .collect();
    let mut ours = HashSet::new();
    while let Some(pid) = next.pop() {
        if ours.insert(pid) {
            next.extend(children.get(&pid).into_iter().flatten());
        }
    }
    ours
}

/// What `pid` holds, compressed and swapped pages included (the Activity
/// Monitor's number): on a pressed Mac the resident size hides most of it.
#[cfg(target_os = "macos")]
pub fn footprint(pid: u32) -> Option<u64> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the flavor matches the buffer's type; a failure leaves it unread.
    let status = unsafe {
        libc::proc_pid_rusage(
            pid as libc::c_int,
            libc::RUSAGE_INFO_V4,
            info.as_mut_ptr().cast(),
        )
    };
    // SAFETY: zeroed is a valid value, and the call filled it.
    (status == 0).then(|| unsafe { info.assume_init() }.ri_phys_footprint)
}

#[cfg(not(target_os = "macos"))]
pub fn footprint(_pid: u32) -> Option<u64> {
    None
}

/// Bytes written to swap since the Mac started.
#[cfg(target_os = "macos")]
#[allow(deprecated)] // libc points to the `mach2` crate for the host port.
pub fn swapped_out() -> Option<u64> {
    static HOST: std::sync::OnceLock<libc::mach_port_t> = std::sync::OnceLock::new();
    // SAFETY: takes nothing; kept, since each call adds a reference.
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    let mut stats = std::mem::MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    // SAFETY: the flavor and the count match the buffer's type.
    let status = unsafe {
        libc::host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            stats.as_mut_ptr().cast(),
            &mut count,
        )
    };
    if status != libc::KERN_SUCCESS {
        return None;
    }
    // SAFETY: zeroed is a valid value, and the call filled it.
    let pages = unsafe { stats.assume_init() }.swapouts;
    // SAFETY: a read-only query.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    u64::try_from(page).ok().map(|page| pages * page)
}

/// Linux answers with PSI, which already means waiting for memory.
#[cfg(not(target_os = "macos"))]
pub fn swapped_out() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kin(pid: u32, parent: u32, in_task: bool) -> Kin {
        Kin {
            pid,
            parent: Some(parent),
            in_task,
        }
    }

    #[test]
    fn dcc_owns_its_tree_and_what_a_task_left_behind() {
        let processes = [
            kin(10, 1, false),  // the app
            kin(11, 10, true),  // an agent
            kin(12, 11, false), // its MCP server
            kin(20, 1, true),   // a server the task left running
            kin(21, 20, false),
            kin(30, 1, false), // the browser
            kin(31, 30, true), // an editor's helper in the task's folder
        ];
        let mut ours: Vec<u32> = started_by_dcc(&[10], &processes).into_iter().collect();
        ours.sort();
        assert_eq!(ours, [10, 11, 12, 20, 21]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_answers_for_this_process_and_its_swap() {
        assert!(footprint(std::process::id()).unwrap() > 1024 * 1024);
        assert!(swapped_out().is_some());
    }
}
