# Releasing

## Steps
1. Make sure `main` is green in CI.
2. Set the version in `Cargo.toml` (`[workspace.package] version`) and run `cargo check` to update
   `Cargo.lock`.
3. In `CHANGELOG.md`, move the items under **Unreleased** into a new `## [X.Y.Z] - YYYY-MM-DD` section.
   Mirror the highlights in the `<releases>` element of `data/*.metainfo.xml`.
4. Commit, then tag and push:
   ```sh
   git tag -a vX.Y.Z -m "Mimamori X.Y.Z"
   git push origin main vX.Y.Z
   ```
5. The **Release** workflow (`.github/workflows/release.yml`) then:
   - builds the `.deb` on Ubuntu 24.04 (the oldest supported release)
   - publishes a GitHub Release with the `.deb` and `SHA256SUMS`, marked as a pre-release while the version
     is `0.x`
   - adds the package to the signed APT repository on the `gh-pages` branch, which is served by GitHub
     Pages at https://chethankailash.github.io/Mimamori

## APT repository signing key
- Fingerprint: `09E5 5172 FC7C 8727 BAA1  CC19 7832 1DD7 3095 97C3` (RSA 4096, expires 2029-11-30). The
  fingerprint is also kept in `build-aux/apt-repo/FINGERPRINT`, and CI refuses to sign with any other key.
- The private key is stored in the `APT_SIGNING_KEY` Actions secret. **Keep an offline backup.** If the
  key is lost, every user has to re-import a new one.
- To extend the expiry before 2029, import the backup into a temporary `GNUPGHOME`, run
  `gpg --quick-set-expire <fingerprint> 3y`, update the secret, and re-export
  `build-aux/apt-repo/mimamori-archive-keyring.asc`. The next release republishes the public key.
- If the key is compromised: revoke it, generate a new one, and announce the new fingerprint in the README
  and in a release note.

## Test the APT repository locally
`build-aux/apt-repo/update-repo.sh <dir> target/debian/*.deb` builds the same repository layout. It signs
with the default key in `$GNUPGHOME`, so use a throwaway key for local tests.
