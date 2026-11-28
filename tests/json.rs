//! `dashtop --json` : un échantillon, une ligne de JSON, sans terminal. Cas 4 de la étape 8.

use std::process::Command;

#[test]
fn le_json_sort_sur_stdout_et_sort_sans_terminal() {
    let state = std::env::temp_dir().join("dashtop-json-test");
    let out = Command::new(env!("CARGO_BIN_EXE_dashtop"))
        .args(["--json", "--interval", "1"])
        .env("XDG_CONFIG_HOME", "/non/existant/dashtop-json-test")
        .env("XDG_STATE_HOME", &state)
        .output()
        .expect("le binaire doit rendre la main");
    assert!(
        out.status.success(),
        "stderr : {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).expect(&stdout);

    // Ce qu'un script cherche : l'instant, les entités, l'état de chaque source, l'hôte.
    assert!(v["published"].as_u64().unwrap() > 1_700_000_000, "{v}");
    assert!(v["entities"].is_array(), "{v}");
    assert_eq!(v["sources"].as_array().unwrap().len(), 3, "{v}");
    assert!(v["host"]["mem"]["total"].as_u64().unwrap() > 0, "{v}");
    assert!(v["warnings"].is_array(), "{v}");
    // `taken` est une horloge monotone : il ne sort pas dans le JSON.
    assert!(v.get("taken").is_none(), "{v}");
}
