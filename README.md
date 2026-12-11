Outer Loop Context

Agents are ephemeral. Context is durable.

Overview

Outer Loop Context is a proposed runtime-independent persistence layer for the operational context of AI agents responsible for planning, coordination, decision-making, and evaluation.

The goal is to allow an Outer Loop to continue across agent sessions, models, providers, devices, and execution environments without losing the context required to make informed decisions.

Motivation

Agent orchestration often relies on persistent conversations, local files, or a shared filesystem to maintain continuity. These mechanisms couple operational context to a particular agent or execution environment.

An agent should be replaceable without losing the state of the work it coordinates. Context should belong to the work, not to the agent that currently performs it.

Responsibilities

* Persist objectives, constraints, decisions, decision rationale, open questions, progress, and references to evidence.
* Associate context with stable identifiers for tasks, workflows, and projects.
* Provide checkpoints and handoffs that allow another agent to resume work.
* Support versioned updates and detect conflicting or stale writes.
* Make relevant context available without requiring the entire conversation history to be loaded into the model.

Design Principles

* Agent independence: Context must remain available when an agent is replaced or its session ends.
* Runtime independence: A shared filesystem, a specific model provider, and Kubernetes must not be prerequisites.
* Explicit state: Persist operationally relevant state and recorded decisions rather than treating conversation history as the source of truth.
* Bounded context: Retrieve only the context necessary for the current operation, subject to an explicit context budget.
* Traceability: Preserve provenance and distinguish confirmed decisions from unresolved questions and agent-generated proposals.
* Consistency: Prevent stale checkpoints and concurrent updates from silently overwriting newer state.
* Isolation: Enforce access boundaries and avoid persisting credentials or unnecessary sensitive information.

Relationship to the Software Factory

Component	Responsibility
Outer Loop Agent	Planning, coordination, decision-making, and evaluation
Outer Loop Context	Durable operational context and continuity
Allocist	Allocation of agent and computational resources
Delegist	Delegation of execution to coding agents
Execution Runtime	Agent lifecycle, isolation, and physical resource management

The context layer does not select agents, allocate resources, execute tasks, or define the orchestration policy.

Deployment Model

A local filesystem may be used in a single-machine deployment. Remote storage may be used when agents operate across machines or execution environments.

Kubernetes is a potential execution runtime for agent lifecycle management, scheduling, isolation, and reconciliation. Context must remain independently recoverable even when an agent, pod, or cluster is replaced.

Agents may access context directly through an adapter, or an external orchestrator may retrieve and inject it on their behalf.

Non-Goals

* Replacing an issue tracker, workflow engine, or artifact store.
* Preserving every token of every conversation as active context.
* Requiring a specific agent framework, storage technology, transport protocol, or execution runtime.
* Guaranteeing identical model reasoning after a handoff.

Status

Concept stage. The project name, context schema, consistency model, storage adapters, and access protocols remain open design decisions.