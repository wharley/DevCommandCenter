//! The step of a GitHub Actions job that failed, whole and readable, for a
//! reviewer that can search it: without timestamps, colours or the runner's
//! cleanup. `github_checks::failing_step_excerpt` is the short one shown to
//! the person.

use dcc_core::domain::timeline::activity::strip_ansi;

/// As much of the step's end as is kept, in bytes.
const MAX_STEP: usize = 400_000;
const ENDING_LINES: usize = 60;
const ENDING_BYTES: usize = 4_000;

/// `gh` prints a log's escape characters as the two characters `^[`.
pub(super) fn without_colours(log: &str) -> String {
    strip_ansi(&log.replace("^[[", "\u{1b}["))
}

/// From a `gh run view --log-failed` output; empty when there is none.
pub fn failing_step(log: &str) -> String {
    let log = without_colours(log);
    let lines: Vec<&str> = log
        .lines()
        .map(|line| super::github_checks::log_message(line))
        .collect();
    let is_error = |line: &&str| line.starts_with("##[error]");
    let first = lines.iter().position(is_error).unwrap_or(lines.len());
    let start = lines[..first]
        .iter()
        .rposition(|line| line.starts_with("##[group]Run "))
        .unwrap_or(0);
    // To the step's last error: another step's own begins with a group.
    let next = lines[first..]
        .iter()
        .position(|line| line.starts_with("##[group]Run "))
        .map_or(lines.len(), |index| first + index);
    let end = lines[..next]
        .iter()
        .rposition(is_error)
        .map_or(next, |index| index + 1);
    let mut from = end;
    let mut bytes = 0;
    while from > start && bytes + lines[from - 1].len() < MAX_STEP {
        from -= 1;
        bytes += lines[from].len() + 1;
    }
    lines[from..end].join("\n")
}

/// How the step ends: where a tool says what failed.
pub fn ending(step: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    let mut bytes = 0;
    for line in step.lines().rev().filter(|line| !line.trim().is_empty()) {
        let line = line.get(..300).unwrap_or(line);
        bytes += line.len() + 1;
        if lines.len() == ENDING_LINES || bytes > ENDING_BYTES {
            break;
        }
        lines.push(line);
    }
    lines.reverse();
    lines.join("\n")
}

/// Lines that come after a test reported as failed and say why.
const WHY_LINES: usize = 5;

/// The lines where the tool itself reports a failed test, each with what
/// follows it: passing tests print errors of their own, which are not it.
pub(super) fn reported(lines: &[&str]) -> Vec<usize> {
    let failed = |line: &str| {
        let line = line.trim_start();
        ["FAIL ", "FAILED ", "--- FAIL", "✗ ", "× "]
            .iter()
            .any(|mark| line.starts_with(mark))
    };
    let mut kept: Vec<usize> = Vec::new();
    for index in (0..lines.len()).filter(|&index| failed(lines[index])) {
        let from = kept.last().map_or(index, |last| index.max(last + 1));
        kept.extend(from..(index + 1 + WHY_LINES).min(lines.len()));
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_step_that_failed_reads_whole_and_ends_with_what_failed() {
        let line = |text: &str| format!("job\tstep\t2026-12-29T12:31:13.3919327Z {text}\n");
        let mut log = line("##[group]Run npm ci") + &line("installed");
        log += &line("##[group]Run npx vitest run");
        for index in 0..200 {
            log += &line(&format!("\u{1b}[22mTypeError: noise {index}"));
        }
        log += &line("^[[31m FAIL ^[[39m a.test.tsx");
        log += &line("##[error]UrlError: invalid URL");
        log += &line("##[error]Process completed with exit code 1.");
        log += &line("Post job cleanup.");
        let step = failing_step(&log);
        assert!(step.starts_with("##[group]Run npx vitest run\nTypeError: noise 0\n"));
        assert!(step.ends_with("exit code 1."));
        let ending = ending(&step);
        assert!(ending.contains(" FAIL  a.test.tsx\n##[error]UrlError"));
        assert!(!ending.contains("noise 100\n"));
        assert_eq!(failing_step(""), "");
    }

    #[test]
    fn the_short_one_shows_the_failed_test_not_what_passing_ones_print() {
        let line = |text: &str| format!("job\tstep\t2026-12-29T12:31:13.3919327Z {text}\n");
        let mut log = line("##[group]Run npx vitest run");
        for index in 0..200 {
            log += &line(&format!("\u{1b}[22mTypeError: noise {index}"));
        }
        log += &line("^[[31m FAIL ^[[39m a.test.tsx");
        log += &line("UrlError: invalid URL");
        log += &line(" ❯ src/lib/redis.ts:24:7");
        for index in 0..9 {
            log += &line(&format!("summary {index}"));
        }
        log += &line("");
        log += &line("##[error]UrlError: invalid URL");
        assert_eq!(
            super::super::github_checks::failing_step_excerpt(&log),
            "$ npx vitest run\n…\n FAIL  a.test.tsx\nUrlError: invalid URL\n ❯ src/lib/redis.ts:24:7\n\
             summary 0\nsummary 1\nsummary 2\n…\nsummary 7\nsummary 8\n##[error]UrlError: invalid URL"
        );
        assert_eq!(reported(&["× a", "× b", "why"]), [0, 1, 2]);
    }
}
