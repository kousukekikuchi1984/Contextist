[package]
name = "contextist_commit_experiment"
edition = "v0.13.3"
version = "0.1.0"

[dependencies]
ael = { path = ".gen/ael" }

[ael]
ignore = [
    "src/main.rs", "src/lib.rs", "src/model.rs", "src/governance.rs",
    "src/ir.rs", "src/provenance.rs", "src/rationale.rs", "src/agent.rs", "tests/**", "poc/**",
]
