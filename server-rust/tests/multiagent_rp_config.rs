use modularchat_server::{context, presets};
use serde_json::json;

#[test]
fn test_multiagent_presets_use_temperature_sampling() {
    for route in [
        "Deepseek",
        "cbai/deepseek-v4.1-flash",
        "GLM",
        "cbai/glm-5.2",
        "Nemotron",
        "oc-router/nvidia/nemotron-3.5-super-v1:free",
        "Muse",
        "oc-router/meta/muse-spark-open",
    ] {
        let preset = presets::for_route(route);
        assert_eq!(
            preset["sampling"], "temperature",
            "Route {route} under preset {} must support temperature sampling",
            preset["id"]
        );
    }
}

#[test]
fn test_temperature_and_top_p_sampling_applied_in_plan() {
    for (preset_id, route) in [
        ("deepseek-v41-flash", "cbai/deepseek-v4.1-flash"),
        ("glm-52", "cbai/glm-5.2"),
        ("nemotron-35", "Nemotron"),
        ("muse-spark-13", "Muse"),
    ] {
        // With explicit temperature
        let conv_with_temp = json!({
            "presetId": preset_id,
            "routeId": route,
            "effort": "high",
            "temperature": 0.95,
            "settings": {}
        });
        let plan = presets::request(&conv_with_temp, vec![], &json!({}));
        assert_eq!(plan.body["temperature"], 0.95);
        assert_eq!(plan.body["top_p"], 0.95);
        assert_eq!(plan.controls["temperatureSent"], true);

        // Without temperature (null) -> backward compatible: None
        let conv_no_temp = json!({
            "presetId": preset_id,
            "routeId": route,
            "effort": "high",
            "settings": {}
        });
        let plan_no_temp = presets::request(&conv_no_temp, vec![], &json!({}));
        assert!(plan_no_temp.body.get("temperature").is_none());
        assert!(plan_no_temp.body.get("top_p").is_none());
        assert_eq!(plan_no_temp.controls["temperatureSent"], false);
    }
}

#[test]
fn test_multiagent_and_natural_tone_in_system_prompt() {
    let d = json!({
        "conv": {
            "persona": "Alex",
            "prompt": "História com múltiplos personagens na academia.",
            "settings": {}
        },
        "pairs": [],
        "totalPairs": 0,
        "current": {
            "userText": "Olá pessoal",
            "seq": 1,
            "priorParts": []
        }
    });

    let conv = json!({
        "presetId": "deepseek-v41-flash",
        "routeId": "cbai/deepseek-v4.1-flash",
        "effort": "high",
        "settings": {}
    });
    let plan = presets::request(&conv, vec![], &json!({}));
    let ctx = context::assemble(&d, &json!({}), "send", &plan, None).unwrap();

    let sys_content = ctx
        .messages
        .iter()
        .find(|m| m["role"] == "system")
        .and_then(|m| m["content"].as_str())
        .or_else(|| {
            // For user_prefix mode, system prompt is in the first turn user content
            ctx.messages
                .first()
                .and_then(|m| m["content"].as_str())
        })
        .expect("System content must be present in assembled context");

    for required_phrase in [
        "ELENCO E MULTI-AGENTES",
        "Voz e identidade próprias",
        "Interação cruzada entre personagens",
        "Prosa autêntica e natural",
        "Ritmo e tensão orgânica",
    ] {
        assert!(
            sys_content.contains(required_phrase),
            "Faltou a diretriz de multi-agentes: {required_phrase}"
        );
    }
}

#[test]
fn test_nemotron_and_muse_spark_presets_available_in_catalog() {
    let helium = presets::by_id("gemini-helium");
    assert_eq!(helium["id"], "gemini-helium");
    assert_eq!(helium["selectable"], true);
    assert_eq!(helium["groupRoute"], "antigravity:gemini-helium");
    assert_eq!(helium["thinkingCanDisable"], true);
    assert_eq!(helium["efforts"], json!(["low", "medium", "high"]));
    assert_eq!(helium["defaultEffort"], "low");
    assert_eq!(presets::for_route("antigravity:gemini-helium")["id"], "gemini-helium");

    let gemma = presets::by_id("gemma-4");
    assert_eq!(gemma["id"], "gemma-4");
    assert_eq!(gemma["selectable"], true);
    assert_eq!(gemma["groupRoute"], "colab:gemma-4-31b");
    assert_eq!(gemma["label"], "Gemma 4 31B (Colab)");
    assert_eq!(presets::for_route("colab:gemma-4-31b")["id"], "gemma-4");
    assert_eq!(presets::for_route("gemma-4-31b")["id"], "gemma-4");
    assert_eq!(presets::for_route("Gemma4")["id"], "gemma-4");
    assert_eq!(presets::for_route("openrouter/google/gemma-4-31b-it:free")["id"], "gemma-4");
    assert_eq!(presets::for_route("google/gemma-4-31b-it")["id"], "gemma-4");
    assert_ne!(presets::for_route("embeddinggemma-300m")["id"], "gemma-4");

    // Public listing exposes only Gemini Helium and Gemma 4 while retired/hidden presets stay excluded
    let routes = vec![
        "antigravity:gemini-helium".to_string(),
        "Nemotron".to_string(),
        "Muse".to_string(),
        "MiniMaxM3.1".to_string(),
        "Deepseek".to_string(),
        "Opus".to_string(),
        "Sonnet".to_string(),
        "Argon".to_string(),
        "Hydrogen".to_string(),
        "GLM".to_string(),
        "colab:gemma-4-31b".to_string(),
        "Gemma4".to_string(),
    ];
    let public_catalog = presets::public(&routes, &json!({}));
    assert!(
        public_catalog.iter().all(|p| ![
            "nemotron-35",
            "muse-spark-13",
            "minimax-m31",
            "deepseek-v41-flash",
            "claude-opus-5-5",
            "claude-sonnet-5-5",
            "gemini-4-argon-medium",
            "gemini-4-hydrogen",
            "glm-52"
        ]
        .contains(&p["id"].as_str().unwrap()))
    );
    let public_helium = public_catalog
        .iter()
        .find(|p| p["id"] == "gemini-helium")
        .expect("gemini-helium must be visible in presets::public");
    assert_eq!(public_helium["available"], true);
    assert_eq!(public_helium["routes"][0]["id"], "antigravity:gemini-helium");
    let public_gemma = public_catalog
        .iter()
        .find(|p| p["id"] == "gemma-4")
        .expect("gemma-4 must be visible in presets::public");
    assert_eq!(public_gemma["available"], true);
    assert_eq!(public_gemma["routes"][0]["id"], "colab:gemma-4-31b");
}
