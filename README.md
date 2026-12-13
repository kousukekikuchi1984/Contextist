# Contextist

```mermaid
flowchart LR
  A["Agent A · records a decision"] --> S["Contextist · versioned work"]
  S --> W["Objectives · constraints · decisions · evidence"]
  W --> B["Agent B · resumes by work ID"]
```

Contextist is a durable context layer prototype for AI agents that plan, coordinate, decide, and evaluate work. Context belongs to the work. A replacement agent can resume from a work identifier, its objectives and constraints, the decisions in force, and the evidence behind them.

In the Software Factory, the Outer Loop Agent consumes this context. Allocist assigns resources, Delegist hands off execution, and the execution runtime manages agent lifecycles and isolation. Each component can operate independently.

This repository contains the initial design, an Open Ontology experiment, and a durable Rust prototype. The Rust prototype can reopen work, read older revisions, and activate an approved ontology release in one SQLite transaction.

- [Run the durable Rust prototype](docs/durable-rust.md)
- [Run Contextist over MCP with an RDF graph store in Docker](docs/mcp.md)
- [Run a private MCP instance with individual credentials and work updates](docs/private-agent-mcp.md)
- [Run the Open Ontology PoC and automated tests](poc/open-ontology/README.md)
- [Context architecture](docs/architecture.md) and [ontology evolution](docs/ontology-evolution.md)
- [Open Ontology investigation](docs/research/open-ontology.md) and [adoption decision record](docs/adr/0001-ontology-foundation.md)
- [Lean + Veil activation model](formal/README.md) and [formal verification requirements](docs/formal-verification.md)
