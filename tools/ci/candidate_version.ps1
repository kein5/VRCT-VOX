# The version of the candidate a release build makes: package.json's version, which must be one
# version string (1.2.3 or 1.2.3-beta.1) and the same as
# native/app/Cargo.toml's. It goes to the job's next steps as VERSION, through GITHUB_ENV; the
# pattern keeps that one bounded line.
$ErrorActionPreference = 'Stop'

$version = (Get-Content package.json -Raw | ConvertFrom-Json).version
if ($version -isnot [string] -or $version -notmatch '\A[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?\z') {
  throw 'package.json must contain a single version string such as 1.2.3 or 1.2.3-beta.1'
}
# The CPUI app's executable carries its own version (native/app/build.rs), which the packages
# install from 0.9.0.
$appVersion = (Select-String -Path native/app/Cargo.toml -Pattern '^version = "([^"]+)"$' | Select-Object -First 1).Matches[0].Groups[1].Value
if ($appVersion -cne $version) {
  Write-Host "::error::native/app/Cargo.toml version ($appVersion) does not match candidate version ($version)"
  Write-Host "::error::Version mismatch detected. Set every version field to $version before building."
  exit 1
}
"VERSION=$version" | Out-File -FilePath $env:GITHUB_ENV -Encoding utf8 -Append
