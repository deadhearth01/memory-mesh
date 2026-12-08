//! Parda privacy shield (runs only where the `parda` CLI is installed).

use memorymesh::{db, engine, privacy, query};

#[test]
fn pii_is_shielded_from_cloud_agents_but_reasoned_on_locally() {
    if !privacy::enabled() {
        eprintln!("parda not installed: skipping");
        return;
    }
    let c = db::open_memory().unwrap();
    let claim = engine::Claim {
        subject: "user_ravi".into(),
        attribute: "email".into(),
        value: "ravi.kumar@gmail.com".into(),
        ..Default::default()
    };
    let o = engine::remember(&c, &claim, "assistant", "mcp").unwrap();
    let f = db::fact(&c, o.fact_id).unwrap().unwrap();
    assert_eq!(
        f.value, "ravi.kumar@gmail.com",
        "raw value kept locally for exact reasoning"
    );
    assert!(f.pii.as_deref().unwrap_or("").contains("EMAIL"));
    assert!(f.shared_value().starts_with("[EMAIL"));
    let r = query::recall(&c, "user_ravi", "email", None, None).unwrap();
    let shared = query::render_recall(&r, true);
    assert!(!shared.contains("ravi.kumar@gmail.com"), "{shared}");
    // the same email again is still recognised as a duplicate (reasoning uses raw values)
    let again = engine::remember(
        &c,
        &engine::Claim {
            source: Some("crm".into()),
            ..claim
        },
        "crm",
        "mcp",
    )
    .unwrap();
    assert_eq!(again.verdict, engine::Verdict::Duplicate);
}
