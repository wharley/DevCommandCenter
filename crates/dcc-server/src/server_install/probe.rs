//! What the machine is, read before anything is changed on it (Synara,
//! Superset, Orca): system, architecture, glibc, systemd, memory, disk, git,
//! a home that runs programs, a machine id. The script prints its answers
//! between two marks, so a shell banner or a `motd` around them is ignored
//! (Emdash's lesson). Each problem comes with one fix, in Portuguese.

/// Runs with `sh -s`; only POSIX tools, each one optional.
pub const SCRIPT: &str = r#"
echo __DCC_PROBE_BEGIN__
echo "os=$(uname -s 2>/dev/null)"
echo "arch=$(uname -m 2>/dev/null)"
if [ -r /etc/os-release ]; then . /etc/os-release; echo "distro=$PRETTY_NAME"; fi
if [ "$(uname -s)" = Darwin ]; then echo "distro=macOS $(sw_vers -productVersion 2>/dev/null)"; fi
echo "glibc=$(ldd --version 2>/dev/null | head -n1 | grep -o '[0-9][0-9.]*$')"
[ -d /run/systemd/system ] && echo "systemd=1"
command -v loginctl >/dev/null 2>&1 && echo "loginctl=1"
echo "user=$(id -un)"
echo "uid=$(id -u)"
echo "home=$HOME"
if command -v findmnt >/dev/null 2>&1; then
  findmnt -no OPTIONS -T "$HOME" 2>/dev/null | grep -q noexec && echo "home_noexec=1"
fi
[ -s /etc/machine-id ] && echo "machine_id=1"
command -v git >/dev/null 2>&1 && echo "git=1"
command -v curl >/dev/null 2>&1 && echo "curl=1"
command -v tar >/dev/null 2>&1 && echo "tar=1"
if [ -r /proc/meminfo ]; then
  echo "mem_mb=$(awk '/^MemTotal:/ {print int($2/1024)}' /proc/meminfo)"
elif command -v sysctl >/dev/null 2>&1; then
  echo "mem_mb=$(( $(sysctl -n hw.memsize 2>/dev/null || echo 0) / 1048576 ))"
fi
echo "cpus=$(nproc 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null)"
echo "disk_free_mb=$(df -Pk "$HOME" 2>/dev/null | awk 'NR==2 {print int($4/1024)}')"
[ -f /var/run/reboot-required ] && echo "reboot_required=1"
echo __DCC_PROBE_END__
"#;

/// The machine, as the probe read it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    pub os: String,
    pub arch: String,
    pub distro: String,
    pub glibc: Option<(u32, u32)>,
    pub systemd: bool,
    pub loginctl: bool,
    pub user: String,
    pub root: bool,
    pub home: String,
    pub home_noexec: bool,
    pub machine_id: bool,
    pub git: bool,
    pub curl: bool,
    pub tar: bool,
    pub mem_mb: u64,
    pub cpus: u32,
    pub disk_free_mb: u64,
    pub reboot_required: bool,
}

/// Reads the answers between the marks; `None` when the marks are missing
/// (the shell never ran the script).
pub fn parse(output: &str) -> Option<Probe> {
    let start = output.find("__DCC_PROBE_BEGIN__")?;
    let body = &output[start..];
    let end = body.find("__DCC_PROBE_END__")?;
    let mut probe = Probe::default();
    for line in body[..end].lines().skip(1) {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let on = value == "1";
        match key.trim() {
            "os" => probe.os = value.to_string(),
            "arch" => probe.arch = value.to_string(),
            "distro" => probe.distro = value.to_string(),
            "glibc" => {
                let mut parts = value.split('.').map(|part| part.parse::<u32>().ok());
                probe.glibc = match (parts.next().flatten(), parts.next().flatten()) {
                    (Some(major), Some(minor)) => Some((major, minor)),
                    _ => None,
                };
            }
            "systemd" => probe.systemd = on,
            "loginctl" => probe.loginctl = on,
            "user" => probe.user = value.to_string(),
            "uid" => probe.root = value == "0",
            "home" => probe.home = value.to_string(),
            "home_noexec" => probe.home_noexec = on,
            "machine_id" => probe.machine_id = on,
            "git" => probe.git = on,
            "curl" => probe.curl = on,
            "tar" => probe.tar = on,
            "mem_mb" => probe.mem_mb = value.parse().unwrap_or(0),
            "cpus" => probe.cpus = value.parse().unwrap_or(0),
            "disk_free_mb" => probe.disk_free_mb = value.parse().unwrap_or(0),
            "reboot_required" => probe.reboot_required = on,
            _ => {}
        }
    }
    Some(probe)
}

/// The engine's name for the machine's system, if DCC ships one for it.
pub fn target(probe: &Probe) -> Option<(&'static str, &'static str)> {
    let os = match probe.os.as_str() {
        "Linux" => "linux",
        "Darwin" => "macos",
        _ => return None,
    };
    let arch = match probe.arch.as_str() {
        "x86_64" | "amd64" => "x86_64",
        "aarch64" | "arm64" => "aarch64",
        _ => return None,
    };
    Some((os, arch))
}

/// A problem and its one fix. A blocking one stops before anything changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub blocking: bool,
    pub what: String,
    pub fix: String,
}

/// The oldest glibc the Linux engine runs on (Ubuntu 22.04, Debian 12).
const MIN_GLIBC: (u32, u32) = (2, 35);
const MIN_DISK_MB: u64 = 8 * 1024;
const MIN_MEM_MB: u64 = 2 * 1024;

pub fn problems(probe: &Probe) -> Vec<Problem> {
    let mut out = Vec::new();
    let mut block = |what: String, fix: &str| {
        out.push(Problem {
            blocking: true,
            what,
            fix: fix.to_string(),
        })
    };
    if target(probe).is_none() {
        block(
            format!("O DCC não roda em {} {}.", probe.os, probe.arch),
            "Use um Linux (Ubuntu 22.04+, Debian 12+) ou um Mac, em x86_64 ou arm64.",
        );
    }
    if probe.os == "Linux" {
        match probe.glibc {
            Some(found) if found < MIN_GLIBC => block(
                format!(
                    "A glibc da máquina é {}.{}, antiga demais.",
                    found.0, found.1
                ),
                "Atualize o sistema para Ubuntu 22.04+ ou Debian 12+.",
            ),
            None => block(
                "A máquina não tem glibc (Alpine ou parecido).".to_string(),
                "Use Ubuntu ou Debian; o DCC não roda com musl.",
            ),
            _ => {}
        }
    }
    if probe.home_noexec {
        block(
            format!(
                "A pasta {} está montada com noexec: programas não rodam dali.",
                probe.home
            ),
            "Remonte a pasta sem noexec ou use outro usuário.",
        );
    }
    if !probe.git {
        block(
            "A máquina não tem git.".to_string(),
            "Instale o git (no Ubuntu: apt install git) e tente de novo.",
        );
    }
    if !probe.tar {
        block(
            "A máquina não tem tar.".to_string(),
            "Instale o tar (no Ubuntu: apt install tar) e tente de novo.",
        );
    }
    if probe.disk_free_mb < MIN_DISK_MB {
        block(
            format!("Só {} GB livres no disco.", probe.disk_free_mb / 1024),
            "Libere espaço até ter 8 GB livres.",
        );
    }
    if probe.mem_mb < MIN_MEM_MB {
        out.push(Problem {
            blocking: false,
            what: format!("A máquina tem {} MB de memória.", probe.mem_mb),
            fix: "Funciona, mas agentes e builds vão disputar memória; 4 GB ou mais é melhor."
                .to_string(),
        });
    }
    if probe.os == "Linux" && !probe.machine_id {
        out.push(Problem {
            blocking: false,
            what: "O /etc/machine-id está vazio (máquina clonada).".to_string(),
            fix: "Rode systemd-machine-id-setup; sem isso duas máquinas clonadas se confundem."
                .to_string(),
        });
    }
    out
}

/// "Ubuntu 26.04 · x86_64 · 16 GB · 179 GB livres · systemd", as the steps
/// card says it.
pub fn summary(probe: &Probe) -> String {
    let mut parts = vec![
        if probe.distro.is_empty() {
            probe.os.clone()
        } else {
            probe.distro.clone()
        },
        probe.arch.clone(),
    ];
    if probe.mem_mb > 0 {
        parts.push(format!("{} GB", (probe.mem_mb + 512) / 1024));
    }
    parts.push(format!("{} GB livres", probe.disk_free_mb / 1024));
    if probe.systemd {
        parts.push("systemd".to_string());
    }
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The VPS, as the script printed it there (2026-12-15), with a banner
    /// before and a prompt after.
    const VPS: &str = "Welcome to Ubuntu 26.04.1 LTS\n * Documentation: https://help.ubuntu.com\n\
        __DCC_PROBE_BEGIN__\nos=Linux\narch=x86_64\ndistro=Ubuntu 26.04.1 LTS\nglibc=2.43\n\
        systemd=1\nloginctl=1\nuser=root\nuid=0\nhome=/root\nmachine_id=1\ngit=1\ncurl=1\n\
        tar=1\nmem_mb=15995\ncpus=4\ndisk_free_mb=183000\nreboot_required=1\n\
        __DCC_PROBE_END__\nroot@srv:~# ";

    #[test]
    fn the_answers_are_read_between_the_marks_whatever_the_shell_prints() {
        let probe = parse(VPS).unwrap();
        assert_eq!(probe.os, "Linux");
        assert_eq!(probe.glibc, Some((2, 43)));
        assert!(probe.root && probe.systemd && probe.git && probe.reboot_required);
        assert_eq!(probe.mem_mb, 15995);
        assert_eq!(target(&probe), Some(("linux", "x86_64")));
        assert!(problems(&probe).is_empty());
        assert_eq!(
            summary(&probe),
            "Ubuntu 26.04.1 LTS · x86_64 · 16 GB · 178 GB livres · systemd"
        );
        assert_eq!(parse("no marks here"), None);
    }

    #[test]
    fn each_problem_has_one_fix_and_only_the_real_ones_block() {
        let mut probe = parse(VPS).unwrap();
        probe.home_noexec = true;
        probe.git = false;
        probe.glibc = Some((2, 31));
        probe.mem_mb = 1024;
        probe.machine_id = false;
        let found = problems(&probe);
        let blocking: Vec<_> = found.iter().filter(|p| p.blocking).collect();
        assert_eq!(blocking.len(), 3, "{found:?}");
        assert!(blocking.iter().any(|p| p.what.contains("noexec")));
        assert_eq!(found.iter().filter(|p| !p.blocking).count(), 2);
        probe.arch = "riscv64".into();
        assert!(target(&probe).is_none());
        assert!(problems(&probe)[0].what.contains("riscv64"));
    }
}
