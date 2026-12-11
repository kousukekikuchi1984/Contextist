# Contextist

Contextist is a proposed durable context layer for AI agents that plan, coordinate, decide, and evaluate work. Context belongs to the work. A replacement agent can resume from a work identifier, its objectives and constraints, the decisions in force, and the evidence behind them.

In the Software Factory, the Outer Loop Agent consumes this context. Allocist assigns resources, Delegist hands off execution, and the execution runtime manages agent lifecycles and isolation. Each component can operate independently.

This repository contains an initial design and a local proof of concept. The PoC uses Open Ontology to compile Forma models and query an in-memory graph. It also migrates a saved context snapshot to a second ontology release.

- [Run the PoC and automated tests](poc/open-ontology/README.md)
- [Context architecture](docs/architecture.md) and [ontology evolution](docs/ontology-evolution.md)
- [Open Ontology investigation](docs/research/open-ontology.md) and [adoption decision record](docs/adr/0001-ontology-foundation.md)
- [Formal verification requirements](docs/formal-verification.md)
