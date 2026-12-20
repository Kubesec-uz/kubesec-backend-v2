//! Metrics in the Prometheus text format, written by hand (D-128;
//! https://prometheus.io/docs/instrumenting/exposition_formats/): `kubesec_lab_sessions{state}`,
//! `kubesec_lab_queue_length`, `kubesec_lab_provisioning_seconds{kind}` (histogram) and
//! `kubesec_lab_environments{pool}` / `kubesec_lab_capacity{pool}`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

/// Content type of the text format, version 0.0.4.
pub const CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// Upper bounds of the provisioning histogram, in seconds.
const BUCKETS: [f64; 10] = [1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0, 120.0, 300.0, 600.0];

#[derive(Debug, Default, Clone)]
struct Histogram {
    counts: [u64; BUCKETS.len()],
    count: u64,
    sum: f64,
}

/// Observations kept in memory (counters restart with the process, as Prometheus expects).
#[derive(Debug, Default)]
pub struct Metrics {
    provisioning: Mutex<BTreeMap<String, Histogram>>,
}

/// Figures read from the database and the drivers at scrape time.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Snapshot {
    /// Live sessions by state.
    pub sessions: Vec<(String, i64)>,
    /// Queued sessions.
    pub queue_length: i64,
    /// `(pool, environments, capacity)`.
    pub pools: Vec<(String, i64, i64)>,
}

fn label(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

impl Metrics {
    /// Records how long a session took from leaving the queue to ready.
    pub fn provisioned(&self, kind: &str, seconds: f64) {
        let mut all = self
            .provisioning
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let histogram = all.entry(kind.to_owned()).or_default();
        for (count, bound) in histogram.counts.iter_mut().zip(BUCKETS) {
            if seconds <= bound {
                *count += 1;
            }
        }
        histogram.count += 1;
        histogram.sum += seconds;
    }

    /// The text of one scrape.
    pub fn render(&self, snapshot: &Snapshot) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "# HELP kubesec_lab_sessions Live lab sessions by state."
        );
        let _ = writeln!(out, "# TYPE kubesec_lab_sessions gauge");
        for (state, count) in &snapshot.sessions {
            let _ = writeln!(
                out,
                "kubesec_lab_sessions{{state=\"{}\"}} {count}",
                label(state)
            );
        }
        let _ = writeln!(
            out,
            "# HELP kubesec_lab_queue_length Sessions waiting for capacity."
        );
        let _ = writeln!(out, "# TYPE kubesec_lab_queue_length gauge");
        let _ = writeln!(out, "kubesec_lab_queue_length {}", snapshot.queue_length);
        let _ = writeln!(
            out,
            "# HELP kubesec_lab_environments Environments on a pool (sessions and warm ones)."
        );
        let _ = writeln!(out, "# TYPE kubesec_lab_environments gauge");
        for (pool, environments, _) in &snapshot.pools {
            let _ = writeln!(
                out,
                "kubesec_lab_environments{{pool=\"{}\"}} {environments}",
                label(pool)
            );
        }
        let _ = writeln!(
            out,
            "# HELP kubesec_lab_capacity Environments a pool may hold."
        );
        let _ = writeln!(out, "# TYPE kubesec_lab_capacity gauge");
        for (pool, _, capacity) in &snapshot.pools {
            let _ = writeln!(
                out,
                "kubesec_lab_capacity{{pool=\"{}\"}} {capacity}",
                label(pool)
            );
        }
        let _ = writeln!(
            out,
            "# HELP kubesec_lab_provisioning_seconds Time from leaving the queue to ready."
        );
        let _ = writeln!(out, "# TYPE kubesec_lab_provisioning_seconds histogram");
        let all = self
            .provisioning
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        for (kind, h) in &all {
            let kind = label(kind);
            for (count, bound) in h.counts.iter().zip(BUCKETS) {
                let _ = writeln!(
                    out,
                    "kubesec_lab_provisioning_seconds_bucket{{kind=\"{kind}\",le=\"{bound}\"}} {count}"
                );
            }
            let _ = writeln!(
                out,
                "kubesec_lab_provisioning_seconds_bucket{{kind=\"{kind}\",le=\"+Inf\"}} {}",
                h.count
            );
            let _ = writeln!(
                out,
                "kubesec_lab_provisioning_seconds_sum{{kind=\"{kind}\"}} {}",
                h.sum
            );
            let _ = writeln!(
                out,
                "kubesec_lab_provisioning_seconds_count{{kind=\"{kind}\"}} {}",
                h.count
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_format_has_help_type_and_cumulative_buckets() {
        let metrics = Metrics::default();
        metrics.provisioned("k8s", 3.0);
        metrics.provisioned("k8s", 40.0);
        let text = metrics.render(&Snapshot {
            sessions: vec![("ready".to_owned(), 2)],
            queue_length: 1,
            pools: vec![("lab-pool-01".to_owned(), 3, 8)],
        });
        for line in [
            "# TYPE kubesec_lab_sessions gauge",
            "kubesec_lab_sessions{state=\"ready\"} 2",
            "kubesec_lab_queue_length 1",
            "kubesec_lab_environments{pool=\"lab-pool-01\"} 3",
            "kubesec_lab_capacity{pool=\"lab-pool-01\"} 8",
            "# TYPE kubesec_lab_provisioning_seconds histogram",
            "kubesec_lab_provisioning_seconds_bucket{kind=\"k8s\",le=\"2\"} 0",
            "kubesec_lab_provisioning_seconds_bucket{kind=\"k8s\",le=\"5\"} 1",
            "kubesec_lab_provisioning_seconds_bucket{kind=\"k8s\",le=\"60\"} 2",
            "kubesec_lab_provisioning_seconds_bucket{kind=\"k8s\",le=\"+Inf\"} 2",
            "kubesec_lab_provisioning_seconds_sum{kind=\"k8s\"} 43",
            "kubesec_lab_provisioning_seconds_count{kind=\"k8s\"} 2",
        ] {
            assert!(text.lines().any(|l| l == line), "{line} missing in\n{text}");
        }
        assert!(text.ends_with('\n'));
    }
}
