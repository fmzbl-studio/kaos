# Contributing to Kaos

Bug reports, documentation fixes, tests, and focused pull requests are welcome.
For a large change, open an issue describing the problem and proposed behavior
before implementing it. Check existing issues and pull requests first.

## Development setup

Install stable Rust with `rustfmt` and `clippy`, then clone the repository:

```sh
git clone https://github.com/fmzbl/kaos.git
cd kaos
cargo build --locked
```

Rebis is bundled in `vendor/rebis-lang`; no sibling checkout or submodule fetch
is required. The default build includes the terminal UI and HTTP providers.
Native applications use additional system libraries; see
[the CI workflow](.github/workflows/ci.yml) for the Ubuntu package list and full
validation commands.

## Making changes

- Keep each pull request focused on one behavior or documentation improvement.
- Include a reproduction, expected behavior, and relevant platform information
  in bug reports. Remove credentials and private prompts from logs.
- Explain the resulting behavior and how you verified it in the pull request.
- Add regression coverage for behavior changes where practical. Documentation
  and formatting changes generally do not need new tests.
- Keep shared logic in the appropriate workspace crate rather than duplicating
  it across front ends.
- Keep vendored Rebis changes separate and document their provenance in
  [vendor/README.md](vendor/README.md).

## Validation

Run the checks relevant to your change, starting with:

```sh
cargo fmt --all -- --check
cargo check --workspace --all-features --locked
python3 tests/ui_test_env.py cargo test --locked
```

The test wrapper uses temporary homes and state directories so tests do not
modify your real Kaos configuration. For the full workspace suite:

```sh
python3 tests/ui_test_env.py cargo test --workspace --all-features --locked -- --test-threads=1
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
```

Live-provider tests and benchmarks may require credentials and incur charges;
run them only when needed and document what was actually exercised. Desktop
and terminal interaction checks are described by the commands in CI.

## Repository contents

Keep source, test fixtures, reusable examples, and documentation in their
respective directories. Put local experiments in the ignored `scratch/`
directory. Do not commit runtime state, personal instructions, credentials,
virtual environments, build outputs, or generated video exports.

## Contribution licensing

For new contributions to Kaos, contributors retain copyright and submit
their work under [AGPL-3.0-only](LICENSE). Before merging external work,
maintainers must obtain a signed [contributor license agreement](docs/CONTRIBUTOR_AGREEMENT.md) from the
rights holder or an authorized representative, including employer approval
where needed. Contact [BUSYCAPY SAS](mailto:facu@fmzbl.com) to arrange it.

The agreement must grant BUSYCAPY SAS a perpetual, worldwide, nonexclusive,
irrevocable, royalty-free right to use, reproduce, modify, distribute and
sublicense the contribution and derivative works under both open source and
proprietary commercial terms. Identify third-party material and preserve its
notices. Maintainers must verify coverage and retain the signed agreement
with a record of the contributions it covers before merging.

Submitting a pull request does not grant commercial relicensing rights.
This policy governs upstream acceptance only and leaves all AGPL rights intact.
