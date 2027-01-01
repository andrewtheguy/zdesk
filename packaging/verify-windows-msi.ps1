# Install the MSI packaging/build-windows-msi.ps1 wrote, prove the installed gateway runs from
# where the package put it, remove the package, and prove nothing of it is left; then prove that
# a final release replaces an installed prerelease of the same x.y.z. This is the
# smoke test the release workflow's Windows row and ci/windows/ci.ps1 run; it needs an
# elevated PowerShell 7 (msiexec /qn installs per machine), on a machine whose Program Files
# is theirs to install into.
#Requires -Version 7
param([string] $Msi = 'dist\zdesk-windows-x86_64.msi')
$ErrorActionPreference = 'Stop'
$Msi = (Resolve-Path $Msi).Path
$root = Join-Path $env:ProgramFiles 'zdesk'
$binDir = Join-Path $root 'bin'
$exe = Join-Path $binDir 'zdesk.exe'
# The package must never create, change or remove the operator's config directory.
$config = Join-Path $env:ProgramData 'zdesk'
$configBefore = Test-Path $config

function Invoke-Msiexec([string[]] $Arguments, [string] $What) {
    $log = Join-Path $env:TEMP "zdesk-msi-$What.log"
    $p = Start-Process msiexec -ArgumentList ($Arguments + @('/qn', '/norestart', '/l*v', $log)) -Wait -PassThru
    if ($p.ExitCode -ne 0) {
        Get-Content $log | Select-Object -Last 40
        throw "msiexec $What exited $($p.ExitCode)"
    }
}
function Test-OnMachinePath([string] $Dir) {
    $entries = [Environment]::GetEnvironmentVariable('Path', 'Machine') -split ';'
    [bool]($entries | Where-Object { $_.TrimEnd('\') -ieq $Dir })
}

if (Test-Path $root) { throw "$root exists before the install — remove the previous zdesk first" }

# The install below is silent, so the wizard is checked in the package itself: an MSI with no
# UI shows a progress bar and closes, and the finish page is what tells the operator it
# worked. The tables are read through Windows Installer's own COM object.
$installer = New-Object -ComObject WindowsInstaller.Installer
$db = $installer.OpenDatabase($Msi, 0)
function Read-MsiRows([string] $Sql, [string[]] $Columns) {
    # COM methods echo their (void) results into the pipeline; only the rows may come out.
    $view = $db.OpenView($Sql)
    $null = $view.Execute()
    while ($true) {
        $record = $view.Fetch()
        if ($null -eq $record) { break }
        $row = [ordered]@{}
        for ($i = 0; $i -lt $Columns.Count; $i++) { $row[$Columns[$i]] = $record.StringData($i + 1) }
        [pscustomobject]$row
    }
    $null = $view.Close()
}
$dialogs = @(Read-MsiRows "SELECT ``Dialog`` FROM ``Dialog``" @('Dialog') | ForEach-Object Dialog)
foreach ($dialog in 'WelcomeDlg', 'InstallDirDlg', 'VerifyReadyDlg', 'ProgressDlg', 'ExitDialog') {
    if ($dialogs -notcontains $dialog) { throw "the package has no $dialog page (dialogs: $($dialogs -join ', '))" }
}
# The licence page stays in the table — the dialog set defines it — but the welcome page's Next
# must lead past it: of the NewDialog events on that button the highest-ordered one fires last
# and wins, and it has to be the one zdesk.wxs adds.
$next = Read-MsiRows "SELECT ``Argument``, ``Ordering`` FROM ``ControlEvent`` WHERE ``Dialog_``='WelcomeDlg' AND ``Control_``='Next' AND ``Event``='NewDialog'" @('Argument', 'Ordering') |
    Sort-Object { [int]$_.Ordering } | Select-Object -Last 1
if ($next.Argument -ne 'InstallDirDlg') { throw "the welcome page's Next leads to '$($next.Argument)', not the folder page" }
Write-Host "   the wizard has its $($dialogs.Count) pages, finish page included, and skips the licence page"
$upgradeCode = (Read-MsiRows "SELECT ``Value`` FROM ``Property`` WHERE ``Property``='UpgradeCode'" @('Value')).Value
if (-not $upgradeCode) { throw 'the package has no UpgradeCode' }

# Wrap every call in @(): a function's one-item output unrolls to the bare product code.
function Get-Installed { $installer.RelatedProducts($upgradeCode) }
# A zdesk in a custom folder, which the check of $root above misses, would be replaced by the
# install below and removed with it.
$preinstalled = @(Get-Installed)
if ($preinstalled.Count -ne 0) { throw "zdesk is already installed ($($preinstalled -join ', ')) — remove it first" }

Write-Host ">> installing $Msi"
Invoke-Msiexec @('/i', $Msi) 'install'
foreach ($file in 'bin\zdesk.exe', 'VERSION', 'share\doc\zdesk\zdesk.example.toml', 'share\doc\zdesk\LICENSE') {
    if (-not (Test-Path (Join-Path $root $file))) { throw "the installed tree lacks $file" }
}
Write-Host "   zdesk $((Get-Content (Join-Path $root 'VERSION') -Raw).Trim())"
# The control plane is in the package. Asked of the binary without starting it: a started
# `tui` would bind its port and create its instances directory.
$null = & $exe tui --help
if ($LASTEXITCODE -ne 0) { throw "tui --help exited $LASTEXITCODE" }
# An empty instance config is a new instance under the worker rules, and refused under
# the served ones — so a pass here is those rules, not a flag nobody read.
$null = '' | & $exe check-config --worker
if ($LASTEXITCODE -ne 0) { throw "check-config --worker refused an empty instance config (exit $LASTEXITCODE)" }
Write-Host '   the control plane is in the package: tui, and check-config --worker'
if (-not (Test-OnMachinePath $binDir)) { throw "the machine PATH lacks $binDir" }
Write-Host "   $binDir is on the machine PATH"
if ((Test-Path $config) -ne $configBefore) { throw "the install created $config" }

Write-Host '>> removing it'
Invoke-Msiexec @('/x', $Msi) 'uninstall'
if (Test-Path $root) { throw "$root survived the uninstall" }
if (Test-OnMachinePath $binDir) { throw "the machine PATH still names $binDir" }
if ((Test-Path $config) -ne $configBefore) { throw "the uninstall touched $config" }
Write-Host '   removed cleanly; the config directory was never touched'

# The MSI's version is x.y.z without the pre-release suffix, so a prerelease and its final release
# share one. The counterpart to the package under test is built from its own administrative image
# with only VERSION changed: a final release gets an x.y.z-rc.1 before it, a prerelease gets its
# x.y.z after it.
$work = Join-Path $env:TEMP "zdesk-msi-upgrade-$PID"
try {
    if (Test-Path $work) { Remove-Item -Recurse -Force $work }
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    Invoke-Msiexec @('/a', $Msi, "TARGETDIR=$work\admin") 'admin-image'
    $stage = (Get-ChildItem -Recurse -File -Filter VERSION "$work\admin" | Select-Object -First 1).DirectoryName
    if (-not $stage) { throw "the administrative image of $Msi has no VERSION" }
    $label = (Get-Content (Join-Path $stage 'VERSION') -Raw).Trim()
    $core = $label -replace '[-+].*$', ''
    $other = Join-Path $work 'counterpart.msi'
    if ($label -eq $core) {
        $preLabel = "$core-rc.1"; $preMsi = $other; $finalLabel = $label; $finalMsi = $Msi; $otherLabel = $preLabel
    } else {
        $preLabel = $label; $preMsi = $Msi; $finalLabel = $core; $finalMsi = $other; $otherLabel = $finalLabel
    }
    [System.IO.File]::WriteAllText((Join-Path $stage 'VERSION'), "$otherLabel`n")
    & wix build -arch x64 -ext WixToolset.UI.wixext -d "Version=$core" -d "Stage=$stage" -o $other packaging\windows\zdesk.wxs
    if ($LASTEXITCODE -ne 0) { throw "wix build of the counterpart package failed (exit $LASTEXITCODE)" }

    Write-Host ">> upgrading $preLabel to $finalLabel (both $core to Windows Installer)"
    $products = @()
    foreach ($step in @($preLabel, $preMsi), @($finalLabel, $finalMsi)) {
        Invoke-Msiexec @('/i', $step[1]) "install-$($step[0])"
        $installed = (Get-Content (Join-Path $root 'VERSION') -Raw).Trim()
        if ($installed -ne $step[0]) { throw "installing $($step[0]) left VERSION $installed" }
        $now = @(Get-Installed)
        if ($now.Count -ne 1) { throw "$($now.Count) products installed after $($step[0]), not 1" }
        $products += $now[0]
    }
    if ($products[0] -eq $products[1]) { throw "$finalLabel did not replace the product of $preLabel" }
    if (-not (Test-OnMachinePath $binDir)) { throw "the machine PATH lost $binDir in the upgrade" }
    Write-Host "   $finalLabel replaced ${preLabel}: one product installed, bin still on the PATH"

    Invoke-Msiexec @('/x', $finalMsi) 'uninstall-final'
    if (Test-Path $root) { throw "$root survived removing the upgraded install" }
    if (Test-OnMachinePath $binDir) { throw "the machine PATH still names $binDir after the upgraded install's removal" }
    if ((Test-Path $config) -ne $configBefore) { throw "the upgrade touched $config" }
    Write-Host '   the upgraded install removed cleanly'
} finally {
    # Leave no product behind if a check above threw mid-way: nothing was installed before it.
    foreach ($product in @(Get-Installed)) { Start-Process msiexec -ArgumentList @('/x', $product, '/qn', '/norestart') -Wait | Out-Null }
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
