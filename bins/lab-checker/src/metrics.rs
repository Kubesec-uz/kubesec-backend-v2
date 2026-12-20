//! The checker's metrics, written in the Prometheus text format by hand (D-128,
//! https://prometheus.io/docs/instrumenting/exposition_formats/): `kubesec_lab_check_runs_total`
//! by `result` (`passed`, `failed`, `error`).

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

/// Counters since the process started.
#[derive(Debug, Default)]
pub struct Metrics {
    passed: AtomicU64,
    failed: AtomicU64,
    error: AtomicU64,
}

impl Metrics {
    /// Counts a finished run (`passed`, `failed` or `error`).
    pub fn ran(&self, result: &str) {
        let counter = match result {
            "passed" => &self.passed,
            "failed" => &self.failed,
            _ => &self.error,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    /// The exposition text (`text/plain; version=0.0.4`).
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str("# HELP kubesec_lab_check_runs_total Check runs finished, by result.\n");
        out.push_str("# TYPE kubesec_lab_check_runs_total counter\n");
        for (result, counter) in [
            ("passed", &self.passed),
            ("failed", &self.failed),
            ("error", &self.error),
        ] {
            let _ = writeln!(
                out,
                "kubesec_lab_check_runs_total{{result=\"{result}\"}} {}",
                counter.load(Ordering::Relaxed)
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_format() {
        let metrics = Metrics::default();
        metrics.ran("passed");
        metrics.ran("error");
        metrics.ran("error");
        let text = metrics.render();
        assert!(text.contains("# TYPE kubesec_lab_check_runs_total counter\n"));
        assert!(text.contains("kubesec_lab_check_runs_total{result=\"passed\"} 1\n"));
        assert!(text.contains("kubesec_lab_check_runs_total{result=\"failed\"} 0\n"));
        assert!(text.contains("kubesec_lab_check_runs_total{result=\"error\"} 2\n"));
    }
}
