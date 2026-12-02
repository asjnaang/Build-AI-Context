# Release operations

| Target | Version source | Workflow | Release record |
| --- | --- | --- | --- |
| PyPI | [pyproject.toml](../../pyproject.toml) | [Python publish](../../.github/workflows/python-publish.yml) | Version tag and GitHub release |
| VS Code | [package.json](../../ide/vscode/package.json) | [IDE hosts](../../.github/workflows/ide-hosts.yml) | `vscode-vX.Y.Z` tag |
| JetBrains | [gradle.properties](../../ide/intellij/gradle.properties) | [IDE hosts](../../.github/workflows/ide-hosts.yml) | `jetbrains-vX.Y.Z` tag |

Bump only the target version and merge to `main`. The workflows check store versions and tags before uploading. PyPI skips development versions. For a failed upload, inspect the workflow and rerun its failed jobs. JetBrains may moderate a stable submission after upload. Verify the update is publicly downloadable before announcing availability.

PyPI and VS Code use Trusted Publishing. JetBrains uses the `JETBRAINS_MARKETPLACE_TOKEN` environment secret on the `jetbrains-marketplace` GitHub environment. Account setup, agreement acceptance, and moderation happen in the store dashboards.

- [PyPI Trusted Publishing](https://docs.pypi.org/trusted-publishers/)
- [VS Code publishing](https://code.visualstudio.com/api/working-with-extensions/publishing-extension)
- [JetBrains plugin upload](https://plugins.jetbrains.com/docs/marketplace/plugin-upload.html)

For local builds, use the [VS Code](../../ide/vscode/README.md#install) or [IntelliJ Platform](../../ide/intellij/plugin/README.md#install) instructions. The [JetBrains submission image](media/marketplace-1200x760.png) remains available if the store requests it during review.
