//! `policy` checks: a Rego module in `package lab` over the collected objects, evaluated with
//! regorus (D-146). The check passes when the set `data.lab.deny` is empty.

use std::num::NonZeroU32;
use std::time::Duration;

use regorus::utils::limits::ExecutionTimerConfig;

/// Wall-clock limit of one evaluation.
const EVALUATION_LIMIT: Duration = Duration::from_secs(2);

/// How many entries `data.lab.deny` has for `input` (an undefined value counts as none; a module
/// without a `deny` rule is an error).
pub fn deny(rego: &str, input: &serde_json::Value) -> anyhow::Result<usize> {
    let mut engine = regorus::Engine::new();
    engine.set_execution_timer_config(ExecutionTimerConfig {
        limit: EVALUATION_LIMIT,
        check_interval: NonZeroU32::MIN,
    });
    engine.add_policy("lab.rego".to_owned(), rego.to_owned())?;
    engine.set_input(regorus::Value::from_json_str(&input.to_string())?);
    let result = engine.eval_rule("data.lab.deny".to_owned())?;
    if result == regorus::Value::Undefined {
        return Ok(0);
    }
    Ok(result.as_set()?.len())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const PRIVILEGED: &str = r#"
package lab

deny contains msg if {
  some pod in input.objects
  some container in pod.spec.containers
  container.securityContext.privileged == true
  msg := sprintf("%s/%s", [pod.metadata.name, container.name])
}
"#;

    fn pod(name: &str, privileged: bool) -> serde_json::Value {
        json!({"metadata": {"name": name}, "spec": {"containers": [
            {"name": "c", "securityContext": {"privileged": privileged}}
        ]}})
    }

    #[test]
    fn deny_counts_the_violations() {
        let none = json!({"objects": [pod("a", false)]});
        assert_eq!(deny(PRIVILEGED, &none).unwrap(), 0);
        let two = json!({"objects": [pod("a", true), pod("b", true), pod("c", false)]});
        assert_eq!(deny(PRIVILEGED, &two).unwrap(), 2);
        assert_eq!(deny(PRIVILEGED, &json!({"objects": []})).unwrap(), 0);
        assert!(
            deny("package lab\ndeny contains", &none).is_err(),
            "a syntax error"
        );
        assert!(
            deny("package lab\nallow := true", &none).is_err(),
            "no deny rule"
        );
    }
}
