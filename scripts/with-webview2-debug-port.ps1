# Runs a command with a WebView2 browser argument added by registry policy,
# then puts the policy key back exactly as it was, whether the command passes,
# fails or cannot start. The exit code is the command's.
#
#   with-webview2-debug-port.ps1 -Key <registry path> -Name <app.exe> -Flag <argument> -Run '<command line>'
#
# Why (DESIGN.md D304): msedgedriver opens the WebView's DevTools port by
# passing --remote-debugging-port through WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS,
# which WebView2 150+ ignores in an elevated host, and the GitHub Windows
# runners run elevated. The AdditionalBrowserArguments policy still reaches
# the runtime. The key may hold other apps' values and this app's own, so the
# flag is merged into what is there and nothing else is touched.
#
# Windows PowerShell 5.1 compatible: crates/tasqx-cli/tests/webview2_policy.rs
# runs it under `powershell` against a scratch HKCU key.
param(
    [Parameter(Mandatory = $true)] [string] $Key,
    [Parameter(Mandatory = $true)] [string] $Name,
    [Parameter(Mandatory = $true)] [string] $Flag,
    # One command line, run as a script block: under -File, PowerShell would
    # bind a trailing `-NoProfile` or the like as a parameter of this script.
    [Parameter(Mandatory = $true)] [string] $Run
)
$ErrorActionPreference = 'Stop'

# The topmost missing ancestor, so everything this script creates is removed.
$created = $null
$probe = $Key
while (-not (Test-Path -LiteralPath $probe)) {
    $created = $probe
    $probe = Split-Path -Path $probe -Parent
    if ([string]::IsNullOrEmpty($probe)) { break }
}
# Without -Force: New-Item -Force on an existing registry key replaces it with
# an empty one. Only a missing key is created, parents and all.
if ($null -ne $created) { New-Item -Path $Key -Force | Out-Null }

$item = Get-Item -LiteralPath $Key
$prior = $item.GetValue($Name, $null, 'DoNotExpandEnvironmentNames')
$priorKind = if ($null -ne $prior) { $item.GetValueKind($Name) } else { $null }

$code = 1
try {
    $merged = if ([string]::IsNullOrWhiteSpace([string]$prior)) { $Flag }
              elseif ((" $prior ").Contains(" $Flag ")) { [string]$prior }
              else { "$prior $Flag" }
    Set-ItemProperty -LiteralPath $Key -Name $Name -Value $merged -Type String

    $global:LASTEXITCODE = 0
    & ([scriptblock]::Create($Run))
    $code = $LASTEXITCODE
    if ($null -eq $code) { $code = 0 }
} finally {
    if ($null -ne $created) {
        Remove-Item -LiteralPath $created -Recurse -Force -ErrorAction SilentlyContinue
    } elseif ($null -ne $prior) {
        Set-ItemProperty -LiteralPath $Key -Name $Name -Value $prior -Type $priorKind
    } else {
        Remove-ItemProperty -LiteralPath $Key -Name $Name -ErrorAction SilentlyContinue
    }
}
exit $code
