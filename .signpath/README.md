# Turning on code signing

The build in `.github/workflows/build.yml` signs releases as soon as SignPath is connected. Until then it builds the
same installer unsigned.

1. Apply at <https://signpath.org/apply>.
2. In SignPath, once the project is accepted:
   - link the trusted build system **GitHub.com** to the project (slug `vpn-connect`),
   - add two artifact configurations: `programs` with the contents of `programs.xml`, and `installer` with
     `installer.xml`,
   - use a signing policy with the slug `release-signing`, and create an API token for a user who may submit to it.
3. In this repository, under **Settings**, **Secrets and variables**, **Actions**:
   - secret `SIGNPATH_API_TOKEN`: the API token,
   - variable `SIGNPATH_ORGANIZATION_ID`: the organisation ID. This is what switches signing on.
   - variables `SIGNPATH_PROJECT_SLUG` and `SIGNPATH_POLICY_SLUG`, only if the slugs differ from the ones above.

A release then asks for two approvals in SignPath: first for the two programs, then for the installer that contains
them. The build waits up to an hour for each.

The other files in the installer are unmodified binaries from the openconnect and Wintun projects (see
`THIRD-PARTY.md`). They keep the signature, or lack of one, that they came with.
