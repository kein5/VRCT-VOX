# The candidate version must match the app and fit one GITHUB_ENV line.
$ErrorActionPreference = 'Stop'

$version = (Select-String -Path pyproject.toml -Pattern '^version = "([^"]+)"$' | Select-Object -First 1).Matches[0].Groups[1].Value
if ($version -isnot [string] -or $version -notmatch '\A[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?\z') {
  throw 'Invalid pyproject.toml version'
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
