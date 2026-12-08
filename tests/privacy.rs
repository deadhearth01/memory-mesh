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

#[test]
fn attribute_context_lets_parda_catch_identifiers() {
    if !privacy::enabled() {
        eprintln!("parda not installed: skipping");
        return;
    }
    let c = db::open_memory().unwrap();
    // (attribute, value, expected PII kind or "" for none)
    let cases = [
        ("email", "priya.sharma@example.com", "EMAIL"),
        ("phone", "+91 98765 43210", "PHONE"),
        ("pan_number", "ABCDE1234F", "PAN"),
        ("aadhaar", "2345 6789 0123", "AADHAAR"),
        ("card", "4111 1111 1111 1111", "CARD"),
        ("python_version", "3.12.4", ""),
        ("os", "ubuntu-22.04", ""),
        ("diet", "vegetarian", ""),
    ];
    for (i, (attr, value, kind)) in cases.iter().enumerate() {
        let o = engine::remember(
            &c,
            &engine::Claim {
                subject: format!("person_{i}"),
                attribute: attr.to_string(),
                value: value.to_string(),
                ..Default::default()
            },
            "codex",
            "mcp",
        )
        .unwrap();
        let f = db::fact(&c, o.fact_id).unwrap().unwrap();
        assert_eq!(f.value, *value, "raw value kept locally");
        if kind.is_empty() {
            assert!(
                f.pii.is_none(),
                "{attr}={value} wrongly flagged as {:?}",
                f.pii
            );
            assert_eq!(f.shared_value(), *value);
        } else {
            assert!(
                f.pii.as_deref().unwrap_or("").contains(kind),
                "{attr}={value}: expected {kind}, got {:?}",
                f.pii
            );
            assert!(
                !f.shared_value().contains(value),
                "{attr}: raw value shared"
            );
        }
    }
}
