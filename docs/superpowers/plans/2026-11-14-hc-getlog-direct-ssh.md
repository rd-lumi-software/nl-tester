# HC getlog direct SSH configuration

**Goal:** Keep the existing Lumi Tester HC profile loading mechanism, and wire
its SSH connection/file references into `hcGetLog`. HTTP and WebSocket continue
to use the same loaded profile's existing endpoint settings. Use the lab
host-key policy and share the SFTP transport with scenario primitives.
Preserve legacy environment-reference profiles and their strict trust default.

**Architecture:** Share SSH profile/policy types and one connection/auth/SFTP
implementation in the HC runtime. The legacy profile loader accepts either a
complete direct configuration or the existing environment references, rejects
ambiguous mixtures, and resolves direct file references relative to the profile.
Credential files open only at runtime. Existing bounded reads, sanitized errors,
raw evidence policies and no-control-retry behavior stay intact. This task does
not enable scenario live execution or access an HC.
It does not redesign profiles or introduce a new global configuration mechanism.

**Tech stack:** Rust, serde, ssh2, existing fake transport tests. Work in the
requested branch; preserve the existing uncommitted skill changes.

- [x] Add parser regression cases for direct lab configuration without known_hosts,
      strict validation, unknown/mixed fields and relative credential paths.
- [x] Introduce shared SSH connection types and transport; support legacy env
      resolution without mutating environment, and direct path configuration.
- [x] Route scenario log transport through the same implementation; retain its
      public imports and raw collection contract.
- [ ] Test policy decisions, offline resolution, sanitized errors, no retry,
      existing env-profile compatibility and hcGetLog artifact integration.
- [x] Document executable direct profile fields and validate/list behavior.
- [ ] Run focused local tests, formatting and diff checks. Report environmental
      failures without installing dependencies or changing machine settings.

No real credentials, network/device runs, helper scripts or automatic commits.

Verification: targeted `rustfmt --check` and `git diff --check` pass. The local
Cargo test invocation (`--offline`, lib plus e2e_parser_profile,
e2e_hc_contract, scenario_hc_adapter and scenario_loading) stops at dependency
resolution: `ssh2` is absent from the local crates.io cache. Tests/build remain
unverified; no dependencies were installed. Parser tests could not establish a
red/green result for the same reason. Added coverage includes direct/strict
profiles, mixed/unknown fields, relative references, offline loading, serialization
and fake transport forwarding without retry; existing artifact tests are retained.
