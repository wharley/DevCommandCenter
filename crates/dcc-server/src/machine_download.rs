//! `fetch url sha256 file`, for the scripts by which a machine installs what
//! it needs on its own (`machine_audio`, `always_on::aws`): a download that
//! stopped goes on from where it was, and only a file with the right sum is
//! kept. What it prints when it fails is what the person reads.

pub const FETCH: &str = r#"
same() { [ -f "$1" ] && echo "$2  $1" | sha256sum -c - >/dev/null 2>&1; }
fetch() { # url, sha256, file
  if same "$3" "$2"; then return; fi
  if ! same "$3.part" "$2"; then
    code=0
    curl -fsSL --retry 3 --speed-time 60 --speed-limit 1024 -C - -o "$3.part" "$1" 2>/dev/null || code=$?
    case "$code" in
      0) ;;
      23) echo "Faltou espaço em disco"; exit 1 ;;
      *) echo "O download parou no meio"; exit 1 ;;
    esac
    same "$3.part" "$2" || { rm -f "$3.part"; echo "O arquivo baixado veio errado"; exit 1; }
  fi
  mv -f "$3.part" "$3"
}
"#;
