param(
    [Parameter(Mandatory=$true)][ValidatePattern('^[A-Za-z0-9._-]+$')][string]$Distro,
    [Parameter(Mandatory=$true)][ValidatePattern('^[a-f0-9]{64}$')][string]$Sha256
)
$ErrorActionPreference = 'Stop'
# Check the exact requested distro. Never run inside someone's default distro.
$list = ((wsl.exe --list --verbose) -join "`n").Replace([string][char]0, '')
if ($LASTEXITCODE -ne 0 -or $list -notmatch ('(?m)^\s*\*?\s*' + [regex]::Escape($Distro) + '\s+.+\s+2\s*$')) {
    throw "Expected a WSL2 installation named $Distro"
}
$archive = Join-Path $PSScriptRoot 'terminal.tar.gz'
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $Sha256) { throw 'Linux archive checksum mismatch' }
Push-Location $PSScriptRoot
try {
    wsl.exe --distribution $Distro --exec bash ./wsl2.sh ./terminal.tar.gz $Sha256
    if ($LASTEXITCODE -ne 0) { throw "WSL2 check failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}
