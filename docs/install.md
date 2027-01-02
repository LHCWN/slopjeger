# Pilot archive installation

[Documentation](README.md) · [Build from source](../README.md#install-from-source) · [Pilot validation](validation/M4.md)

The Source-only checks workflow builds pilot artifacts for Linux x86-64 and Windows x86-64 with MSVC. The Linux executable links musl statically and runs without a host libc or dynamic loader. Download the platform's artifact from the workflow run for the revision your team reviewed. Extract the workflow download to get the platform archive and its `.sha256` file. Verify the archive against that checksum from the same run. [Workflow definition](../.github/workflows/parser.yml)

## Linux x86-64

From the download directory, verify and extract the pilot under a fresh install directory.

```sh
archive=slopjeger-0.1.0-x86_64-unknown-linux-musl.tar.gz
sha256sum -c "$archive.sha256" && mkdir pilot-install && tar -xzf "$archive" -C pilot-install
./pilot-install/slopjeger-0.1.0-x86_64-unknown-linux-musl/slopjeger --version
```

## Windows x86-64

Run in PowerShell from the download directory.

```powershell
$archive = 'slopjeger-0.1.0-x86_64-pc-windows-msvc.zip'
$expected = ((Get-Content -LiteralPath "$archive.sha256" -Raw).Trim() -split '\s+')[0]
if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $expected) {
    throw 'Pilot archive checksum mismatch'
}
$install = New-Item -ItemType Directory -Path pilot-install
Expand-Archive -LiteralPath $archive -DestinationPath $install.FullName
& (Join-Path $install.FullName 'slopjeger-0.1.0-x86_64-pc-windows-msvc/slopjeger.exe') --version
```

Use `slopjeger --version` to confirm the CLI version, and `build-info/revision.txt` inside the archive to confirm the source revision. The archive includes the locked dependency and feature trees under `build-info/`, the dependency and runtime notices under `notices/`, and the Pathologist notice and inventory under `crates/slopjeger-core/`. Start with `examples/slopjeger.toml` if your project needs local settings. Copy it to the C++ project root as `.slopjeger.toml` and adjust the paths. [Commands and reports](workflows.md)

## Pin and roll back

Keep the approved archive and checksum together. Extract each candidate into its own directory and point the review job at the reviewed binary by absolute path. Record the source revision and checksum with the policy, comparison scope and any accepted baseline. Candidate builds can share a CLI version, so retain the reviewed archive's checksum with the pin.

To roll back, restore the previous binary path and its corresponding policy and baseline, if used. Verify the retained archive checksum before reinstalling. On the same source and base revision, replay a saved JSON review command and confirm its exit status, findings and coverage match the previous run. [Baseline compatibility](architecture/changes.md#compare-findings-and-record-a-baseline)
