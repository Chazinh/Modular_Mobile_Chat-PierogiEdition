use modularchat_server::presets;
use serde_json::json;

#[test]
fn helium_generic_and_medium_high_efforts_preserve_reasoning_controls_and_token_reserve() {
    let mut from_generic = presets::request(
        &json!({
            "presetId": "generic",
            "routeId": "antigravity:gemini-helium",
            "effort": null
        }),
        vec![json!({"role": "user", "content": "Oi"})],
        &json!({}),
    );
    assert_eq!(from_generic.body["model"], "antigravity:gemini-helium");
    assert_eq!(from_generic.body["reasoning_effort"], "low");
    assert!(from_generic.body.get("temperature").is_none());
    let len_default = presets::apply_length(&mut from_generic, &json!({"botChars": 1700, "lengthMode": "target"}));
    assert_eq!(len_default["reasoningReserve"], 2048);
    assert!(from_generic.body["max_tokens"].as_u64().unwrap() > 2048);

    for (effort, reserve) in [("medium", 4096u64), ("high", 8192u64)] {
        for preset_id in ["generic", "gemini-helium"] {
            let mut req = presets::request(
                &json!({
                    "presetId": preset_id,
                    "routeId": "antigravity:gemini-helium",
                    "effort": effort
                }),
                vec![json!({"role": "user", "content": "Oi"})],
                &json!({}),
            );
            assert_eq!(req.body["model"], "antigravity:gemini-helium");
            assert_eq!(req.body["reasoning_effort"], effort);
            assert_eq!(req.controls["requestedEffort"], effort);
            let len = presets::apply_length(&mut req, &json!({"botChars": 1700, "lengthMode": "target"}));
            assert_eq!(len["reasoningReserve"], reserve);
            assert!(req.body["max_tokens"].as_u64().unwrap() > reserve);
        }
    }
}

#[test]
fn migrate_and_resolve_upgrade_helium_and_retire_hydrogen_argon() {
    assert_eq!(
        presets::migrate("generic", "antigravity:gemini-helium", &json!(null)),
        ("antigravity:gemini-helium".into(), "gemini-helium".into(), json!("low"))
    );
    // Retired Hydrogen & Argon migrate cleanly to default (Gemini Helium)
    assert_eq!(
        presets::migrate("generic", "Hydrogen", &json!(null)),
        ("antigravity:gemini-helium".into(), "gemini-helium".into(), json!("low"))
    );
    assert_eq!(
        presets::migrate("generic", "ag/gemini-4-hydrogen-low", &json!(null)),
        ("antigravity:gemini-helium".into(), "gemini-helium".into(), json!("low"))
    );
    assert_eq!(
        presets::migrate("generic", "Argon", &json!(null)),
        ("antigravity:gemini-helium".into(), "gemini-helium".into(), json!("low"))
    );
    assert_eq!(
        presets::migrate("generic", "other/model", &json!(null)),
        ("other/model".into(), "generic".into(), json!(null))
    );

    let resolved = presets::resolve(
        &json!({"presetId": "generic", "routeId": "antigravity:gemini-helium", "effort": "medium"}),
        None,
    )
    .unwrap();
    assert_eq!(resolved["presetId"], "gemini-helium");
    assert_eq!(resolved["routeId"], "antigravity:gemini-helium");
    assert_eq!(resolved["effort"], "medium");
}
