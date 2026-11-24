//! Tests that need Ollama running on this machine with at least one model.
//! Ignored by default. Run them with:
//!
//! ```sh
//! cargo test -p monday-core --test with_ollama -- --ignored
//! ```
//!
//! `MONDAY_TEST_OLLAMA_URL` points them at another Ollama.

use monday_core::notes::{DEFAULT_OLLAMA_URL, ollama};

fn url() -> String {
    std::env::var("MONDAY_TEST_OLLAMA_URL").unwrap_or_else(|_| DEFAULT_OLLAMA_URL.to_owned())
}

#[test]
#[ignore = "needs Ollama running with a model"]
fn ollama_lists_its_models_sorted() {
    let models = ollama::models(&url()).unwrap();
    assert!(!models.is_empty(), "Ollama has no models");
    let mut sorted = models.clone();
    sorted.sort();
    assert_eq!(models, sorted);
}

#[test]
fn an_unreachable_ollama_says_where_it_looked() {
    // Port 1 is never Ollama, so this needs no Ollama at all.
    let error = ollama::models("http://127.0.0.1:1")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("Could not reach Ollama at http://127.0.0.1:1"),
        "{error}"
    );
}
