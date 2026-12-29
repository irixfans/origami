//! Every model New Machine offers has a picture in the shared stills list.

#[test]
fn every_offered_model_has_a_still() {
    let manifest: serde_json::Value = serde_json::from_str(include_str!(
        "../../../resources/identity/stills/manifest.json"
    ))
    .unwrap();
    // Altix 330 is unlisted but offered; releases ship no QEMU for a product that names one.
    let missing: Vec<_> = origami_machine::vocabulary::get()
        .products
        .iter()
        .filter(|p| (!p.unlisted || p.id == "altix330") && p.qemu_program.is_none())
        .map(|p| p.id.as_str())
        .filter(|id| {
            let still = manifest["products"][id].as_str().unwrap_or("");
            manifest["stills"][still]["colour"].as_str().is_none()
        })
        .collect();
    assert!(missing.is_empty(), "no picture for {missing:?}");
}
