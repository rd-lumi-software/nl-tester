# Testcase runs

Local, device-free examples of the `data/components/flow+with/runs` contract.
They verify argument passing, typed outputs and run selection; they do not simulate
a physical device or integrate with HC.

```powershell
cargo run --manifest-path lumi-tester/Cargo.toml -- validate docs/examples/testcase-runs/case.yaml --json
cargo run --manifest-path lumi-tester/Cargo.toml -- list docs/examples/testcase-runs/case.yaml --run full --json
cargo run --manifest-path lumi-tester/Cargo.toml -- run docs/examples/testcase-runs/case.yaml --run full --events-jsonl --output output/testcase-runs
cargo run --manifest-path lumi-tester/Cargo.toml -- run docs/examples/testcase-runs/case.yaml --run full --data docs/examples/testcase-runs/records.json --events-jsonl --output output/testcase-records
```

- `validate/list` without `--run` inspect all runs. Execution selects exactly one;
  selection is optional only when the file declares one run.
- Step keys are positive YAML integers; gaps are allowed and execution is sorted
  numerically. Missing numbers do not refer to another run.
- `with` resolves `data` and previous exported `outputs` in the caller. Child flows
  read `input`; they cannot reach parent `data`, `inputs` or `profile`.
- `cleanup` executes after started execution, including on failures/cancellation.
  Its failures are reported separately and do not prevent subsequent cleanup.
- JSON records are objects or an array of objects, recursively overlaid on `data`.
  Arrays/scalars replace the previous value. CSV fields remain strings; use JSON
  for booleans, numbers, nested objects and arrays.
- Every data record is validated before the first execution. Dataset runs have
  independent sessions/outputs and `record-N/run.json`; the root `run.json`
  summarizes records without copying their input values.
- Protocol commands require no phone. UI flows declare an explicit platform and
  device/browser/account setup through their header/commands. Unused components
  do not initialize drivers or network connections.

The former component prototype (`inputs/input/steps/profile/lifecycle`) remains
accepted as a separate format. Mixing those fields into a `runs` document is an
error. Real/fake binding overrides, new server tools, parallel branches and richer
control flow are outside this change; existing unsupported commands remain errors.
