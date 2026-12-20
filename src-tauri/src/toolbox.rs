//! Only a saved profile can supply executable code to a turn. Drafts are
//! accepted here for diagnostics and validation, never dispatched for execution.
use serde_json::{json, Value};

pub(crate) fn validate_names(settings: &Value) -> Result<(), String> {
    vortallum_agent::validate_tool_names(settings)
}

pub(crate) fn validate(profiles: &Value) -> Result<(), String> {
    vortallum_agent::validate_tool_catalog(profiles)
}

pub(crate) fn diagnostics(args: &Value, vision: bool) -> Result<Value, String> {
    let settings = &args["settings"];
    if !settings.is_object() {
        return Err("invalid_config: settings".into());
    }
    vortallum_agent::tool_diagnostics(
        &json!({
            "vision":vision,"settings": settings, "workspace": settings["workspace"],
            "agent": settings["agent"], "tools_catalog": args["tools_catalog"]
        }),
        settings["engine"] == "demo",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::Service;
    use std::sync::Arc;

    #[test]
    fn catalog_edits_use_profile_revision_and_selection_is_explicit() {
        let dir = tempfile::tempdir().unwrap();
        let open = || Service::open(dir.path().into(), dir.path().into()).unwrap();
        let s = open();
        let call = |op: &str, args: Value| s.api(op, args, Arc::new(|_| {}));
        let boot = call("bootstrap", json!({})).unwrap();
        let mut settings = boot["chat"]["settings"].clone();
        settings["workspace"] = json!(dir.path());
        settings["agent"] = json!(true);
        let mut p = boot["profiles"].clone();
        p["tools_catalog"] = json!([{"name":"custom_count","description":"Report CPU count","runner":"run_bash","code":"nproc"}]);
        let save = |profiles: &Value| {
            call(
                "save_profiles",
                json!({"id":boot["chat"]["id"],"settings":settings,"profiles":profiles}),
            )
        };
        let result = save(&p).unwrap();
        assert_eq!(save(&p).unwrap_err(), "settings_conflict");
        let preview=call("tool_diagnostics",json!({"settings":result["chat"]["settings"],"tools_catalog":result["profiles"]["tools_catalog"]})).unwrap();
        let custom = preview["tools"].as_array().unwrap().last().unwrap();
        assert_eq!(custom["selected"], false);
        assert!(custom["reasons"]
            .as_array()
            .unwrap()
            .contains(&json!("not_selected")));
        let mut p = result["profiles"].clone();
        p["common"]["tools"] = json!(["custom_count"]);
        p["tools_catalog"][0]["code"] = json!("nproc --all");
        let saved = save(&p).unwrap();
        assert_eq!(saved["chat"]["settings"]["tools"], json!(["custom_count"]));
        assert!(saved["chat"]["settings"].get("tools_catalog").is_none());
        drop(s);
        let reopened = open();
        let boot = reopened
            .api("bootstrap", json!({}), Arc::new(|_| {}))
            .unwrap();
        assert_eq!(boot["profiles"], saved["profiles"]);
        let mut p = boot["profiles"].clone();
        p["tools_catalog"] = json!([]);
        let save = |profiles: &Value| {
            reopened.api(
                "save_profiles",
                json!({"id":boot["chat"]["id"],"settings":settings,"profiles":profiles}),
                Arc::new(|_| {}),
            )
        };
        assert_eq!(save(&p).unwrap_err(), "invalid_config: tools");
        p["common"]["tools"] = json!([]);
        assert_eq!(save(&p).unwrap()["profiles"]["tools_catalog"], json!([]));
    }
}
