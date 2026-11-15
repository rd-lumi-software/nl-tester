# Environment profiles and target selection

## Shared environment profile

The intended model is one profile for a named environment, containing component
connection/implementation configuration for App, HC, Cloud or other participants.
Scenario selects the test scope within it. HC-only and full-product scenarios
can conceptually reuse that environment without copying connection details.

The current reusable loader accepts only an `hc` section. A combined profile
is therefore a design proposal until schema, loader, adapters and scope
validation implement it. Do not invent executable `app`, `cloud` or
`components` fields, silently strip them, or claim the combined profile passed.
Keep the conceptual design outside runnable YAML and list the development gap.
Legacy multi-target flows have a different contract.

| Situation | Organization |
| --- | --- |
| App and HC used together in a lab | One conceptual environment profile with component sections |
| Many scenarios share an HC | Reuse one supported HC profile; vary scenario allowlists/workloads |
| Independent lab/staging/production | Separate environment profiles |
| Components have independent reuse or access ownership | Separate configs may help; composition requires explicit loader support |
| Several HCs/apps in one environment | Design named identities/selection as a future requirement; do not guess syntax |

One file per component type is not required. A shared profile does not authorize
running all its components. Do not assume inheritance, includes, merge precedence
or automatic selection. Current scenario references exactly one profile file.

## What target configuration means

- Profile: environment connection identity (HC endpoint/implementation; future
  App extension may configure app/package/browser/device connection identity).
- Scenario: selected scope, business entities/capability and entity allowlist
  or explicitly approved discovery selection.
- Discovery: current inventory, capability/mapping and provenance.
- Lifecycle artifacts: fresh baseline, final state and restore verification.

Do not use profile hints or historical inventory as a live baseline. IDs remain
strings. Input/state index and boolean meaning require explicit API/protocol
mapping; names, list position and cell_idx are not control mappings.

## Supported HC configuration

Start from the actual environment-profile schema/types and
`docs/examples/hc-template-workflow/profiles/hc-lab.profile.yaml`.
It supports HTTP base URL, WS URL, SSH host/port/user, key/passphrase file
references, trust policy and named remote logs. The shipped example has
`adapter: simulated`, loopback endpoints and fake refs. Preserve it; prepare
a separate live profile only for a supported live path and selected environment.

Credential paths resolve relative to the profile. Metadata-only checks are
allowed when required by the loader; never read, print or copy credential
contents. For new HC lab profiles, use the user's standing choice:

```yaml
hostKeyPolicy: lab-accept-presented-key
```

Write this field explicitly; omit `knownHostsFile`. Do not ask for known_hosts,
fingerprints or strict policy, and do not ask the user to approve this choice
again. Still collect required host, port, SSH user and credential file references
when missing; never read their contents. This is an authoring default, not
permission to connect, retry or repair the environment. Preserve existing
explicit policies and follow a later user override. Only if strict is explicitly
selected does its supported known-hosts reference become required.
Do not change machine SSH settings or the runtime's global defaults.
A valid profile does not prove transport, authentication, capture or control works.
