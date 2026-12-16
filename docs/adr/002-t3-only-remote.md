# 002 · T3 Code exclusively owns remote execution

**Accepted · product constraint**

## Context

A developer may want to use another machine for an agent. T3 Code already manages linked environments. Duplicating that infrastructure would add a second machine identity, authorization and recovery model.

## Decision

A local target can use direct harnesses or T3. A linked target requires an active T3 connection and supported T3 capabilities. Resolve identity, delegation, approvals, observation and reconnection through T3. No Axiom remote runner, pairing, tunnel, remote shell transport or proprietary remote scheduling service.

If the connection drops, preserve the original target and thread identity. Do not retry on a different computer. If an operation is unavailable externally, open the relevant T3 surface or mark it unsupported. Axiom may observe an already delegated workflow after reconnecting. It must not promise progress beyond what that T3 host actually owns.

## Verification

[M1](https://github.com/SteoXX/Axiom/issues/6) proves real delegation, disconnect and target identity. [M9](https://github.com/SteoXX/Axiom/issues/32) rejects linked targets on all direct adapters. Verify that remote controls are disabled when T3 is disconnected and outstanding work remains visible.
