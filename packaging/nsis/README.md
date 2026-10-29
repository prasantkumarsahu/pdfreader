# NSIS installer template

`installer.nsi` is the NSIS template from
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager) 0.11.8 (MIT OR Apache-2.0),
with one fix: the uninstaller iterated over `association.ext` instead of
`association.extensions`, so uninstalling left the `.pdf` file association behind.

When upgrading cargo-packager, re-copy its template and re-apply the fix if it is still needed.

It also removes the `<ProgID>_backup` value and an empty restored default value from
`Software\Classes\.pdf` on uninstall, so no registry entries are left behind.
