# Kaos licensing review

See the [public and commercial options](../README.md#license) and
[contribution policy](../CONTRIBUTING.md#contribution-licensing).

## Rights and provenance

The original publication credited Facundo Mendizabal as its sole Git author.
He confirmed ownership of Kaos, Rebis and local Rebis changes and authorized
BUSYCAPY SAS to grant proprietary sublicenses for that work. This records
his representation, not an assignment of copyright. The available history
does not establish independent provenance for every file. No other commit
authors or signed third-party relicensing grants were identified.

Previous AGPL-3.0-or-later grants remain valid. Vendored
[Rebis](../vendor/README.md) retains its AGPL-3.0-or-later public terms.
Kaos uses the version 3 option. Any proprietary agreement must explicitly
cover the Rebis code it includes.

## Dependency review

All 525 registry packages in [Cargo.lock](../Cargo.lock) were screened by
declared license across platforms. No missing declarations were found.
Most offer permissive terms. Preserve applicable notices, license texts,
attributions and modification notices. Honor all parts of AND expressions
and document the selected alternative for OR expressions.

- For bitmaps 2.1.0, im-rc 15.1.0 and sized-chunks 0.6.5 (MPL-2.0+),
  preserve notices and make covered source, including modifications,
  available under the MPL when distributing binaries. Tell recipients
  how to obtain it. See [MPL sections 3.1–3.3](https://www.mozilla.org/MPL/2.0/).
- Inter, Inter Tight, JetBrains Mono, IBM Plex and EB Garamond ship with
  SIL OFL 1.1 notices. Include these when distributing embedded fonts.
  For epaint_default_fonts 0.29.1 also preserve the upstream font notices,
  including Ubuntu Font Licence, OFL, MIT and Bitstream Vera terms.
- Development tools include pyte 0.8.2 (LGPLv3), wcwidth and tiktoken
  (MIT), Pillow (MIT-CMU) and Playwright (Apache-2.0). Review the actual
  versions and dependencies before bundling tools or browser binaries.

This metadata review does not clear a specific binary for distribution.
Before shipping either edition, verify bundled native code, assets, notices
and source delivery for the selected build. Separately review downloaded
plugins, collections, external tools and unpinned dependencies. Commercial
terms cannot waive independent third-party obligations.

## Release checks

Run `python3 scripts/license_audit.py` with Python 3.11+ to regenerate
`artifacts/licensing/inventory.csv` and `evidence.zip`. These local review
files cover all locked registry dependencies, including optional and build
dependencies. The initial scan found 63 packages without a matching notice
filename. Check blank rows against upstream sources at the exact version.
Review the other files too, since a filename alone cannot establish coverage.
Assemble notices for what ships, including nested material such as ring's
BoringSSL code. The evidence archive is not a distribution notice bundle.

- **Commercial speech integration requires clearance.**
  [Kaos speech](../kaos-agent/src/speaking.rs) loads
  [eSpeak NG](https://github.com/espeak-ng/espeak-ng) (GPL-3.0-or-later)
  in-process and registers callbacks. Do not assume dynamic loading avoids
  copyleft. Before proprietary distribution, obtain appropriate rights,
  exclude the integration from that build or obtain legal clearance for
  the specific arrangement. AGPLv3 section 13 addresses combinations with
  GPLv3 code and preserves the GPL terms on that code.
- Check installed versions of ALSA (LGPL-2.1-or-later), PocketSphinx and
  SphinxBase (BSD variants), voice data and models separately. Review
  linking, replacement, source and attribution obligations where applicable.
- For AGPL binaries, provide corresponding source under section 6. For
  modified versions supporting remote network interaction, prominently
  offer interacting users the corresponding source at no charge under
  section 13. Preserve existing notices and mark modifications as required.
- Before signing a proprietary deal, document the scope of the owner's
  authorization in a signed instrument covering Kaos and Rebis revisions,
  verify all subsequent contributor grants, and have Uruguayan counsel
  assess formalities and registration under
  [Law 9,739, article 8](https://www.impo.com.uy/bases/leyes/9739-1937/8).
  The [agreement template](CONTRIBUTOR_AGREEMENT.md) can identify existing
  work by an attached schedule. Have counsel review it before signature.
  Specify covered versions, permitted uses, redistribution, third-party
  exclusions, fees, term, support, warranties and liability in the separate
  customer agreement. No customer rights arise from this checklist.
