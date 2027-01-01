#![no_main]

use libfuzzer_sys::fuzz_target;
use swarm_domain::{MAX_COMPONENT_BYTES, MAX_PATH_COMPONENTS, sanitize_path};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(path) = sanitize_path(text) else {
        return;
    };
    let normalized = path.as_str();
    assert_eq!(normalized, text);
    assert!(!normalized.is_empty());
    assert!(!normalized.starts_with('/'));
    assert!(!normalized.contains('\\'));
    assert!(!normalized.contains(':'));
    assert!(!normalized.chars().any(char::is_control));
    assert!(!path.components().is_empty());
    assert!(path.components().len() <= MAX_PATH_COMPONENTS);
    assert_eq!(path.components().join("/"), normalized);
    for component in path.components() {
        assert!(!component.is_empty());
        assert_ne!(component, ".");
        assert_ne!(component, "..");
        assert!(component.len() <= MAX_COMPONENT_BYTES);
        assert!(!component.ends_with('.'));
        assert!(!component.ends_with(' '));
        assert!(!component.chars().any(|character| {
            matches!(character, '<' | '>' | '"' | '|' | '?' | '*') || character.is_control()
        }));
    }
});
