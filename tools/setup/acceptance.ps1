# Run the Windows acceptance path from the exact candidate and write evidence.
#
# Run in Windows PowerShell 5.1 in the signed-in desktop session, as the
# standard account under test:
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\setup\acceptance.ps1 `
#       -Candidate DIR -Kickstart ROM -Kickstart13 ROM -Output FILE -PublishRun ID -PublishSha256 HEX `
#       [-UacConfirmed] [-EditorConfirmed]
#
# It copies the candidate's zip, install.ps1, and SHA256SUMS into a private
# folder beside FILE, checks them, and installs with -Archive, -Checksums, and
# -VSCode into an isolated prefix and APPDATA; the installer takes the VS Code
# extension from the Marketplace, and the record names the installed version
# with the publish-vscode run (-PublishRun) and the VSIX SHA-256 from its
# summary (-PublishSha256). This is the clean-install
# acceptance: rc24 must not be registered beforehand, so the first install
# installs it through the administrator (UAC) step; a second install of the
# same candidate must reuse that registration without asking. The script runs
# the PC hello with GCC, the Amiga hello, the four hosted-amiga corpus
# programs, file-copier on hosted-amiga-13, and the return-1 negative in
# FS-UAE, and writes FILE as JSON for `make acceptance-check`. -Kickstart is the
# Kickstart 3.1 A1200 ROM; -Kickstart13 is the Kickstart 1.3 ROM the
# hosted-amiga-13 run boots an A500 with. The 3.1 ROM is recorded by name and
# SHA-256 only. -UacConfirmed and -EditorConfirmed record
# what the person saw: the UAC prompt of this run and a Build/Run in FS-UAE from
# VS Code; without them an interactive console asks at the end. A record whose
# facts did not all hold is still written, and the script then exits 1.
# FILE must be a plain local path, not under a junction or an 8.3 short name.
#
# This runs the self-built candidate installer with the caller's privileges.
# Do not point it at an untrusted candidate.

[CmdletBinding(PositionalBinding = $false)]
param(
    [Parameter(Mandatory = $true)][string]$Candidate,
    [Parameter(Mandatory = $true)][string]$Kickstart,
    [Parameter(Mandatory = $true)][string]$Kickstart13,
    [Parameter(Mandatory = $true)][string]$Output,
    [Parameter(Mandatory = $true)][string]$PublishRun,
    [Parameter(Mandatory = $true)][string]$PublishSha256,
    [switch]$UacConfirmed,
    [switch]$EditorConfirmed
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

$Hello = 'Hello, Amiga, from Clorraine!'
$Repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$CorpusNames = 'file-copier', 'string-parser', 'buffer-container', 'volatile-mmio'

function Stop-Acceptance([int]$Code, [string]$Message) {
    [Console]::Error.WriteLine("acceptance: $Message")
    exit $Code
}

function Write-Note([string]$Text) { [Console]::Out.WriteLine("acceptance: $Text") }

function Get-Sha256([string]$Path) {
    return (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash.ToLowerInvariant()
}

# The SHA-256 of text after removing carriage returns, as the checker hashes
# the corpus goldens.
function Get-NormalizedSha256([string]$Path) {
    $bytes = [IO.File]::ReadAllBytes($Path) | Where-Object { $_ -ne 13 }
    $sha = [Security.Cryptography.SHA256]::Create()
    try { $hash = $sha.ComputeHash([byte[]]@($bytes)) } finally { $sha.Dispose() }
    return (($hash | ForEach-Object { $_.ToString('x2') }) -join '')
}

# Quotes one argument so the child's command-line parser sees it unchanged.
function ConvertTo-Argument([string]$Text) {
    if ($Text -ne '' -and $Text -notmatch '[\s"]') { return $Text }
    $builder = New-Object Text.StringBuilder
    [void]$builder.Append('"')
    $slashes = 0
    foreach ($char in $Text.ToCharArray()) {
        if ($char -eq [char]'\') { $slashes++; continue }
        if ($char -eq [char]'"') { [void]$builder.Append([char]'\', 2 * $slashes + 1) }
        elseif ($slashes -gt 0) { [void]$builder.Append([char]'\', $slashes) }
        $slashes = 0
        [void]$builder.Append($char)
    }
    if ($slashes -gt 0) { [void]$builder.Append([char]'\', 2 * $slashes) }
    [void]$builder.Append('"')
    return $builder.ToString()
}

# Runs a program with no console input, so the installer takes its
# non-interactive path, and returns its exit code and both streams.
function Invoke-Child([string]$File, [string[]]$Arguments, [string]$Directory) {
    $info = New-Object Diagnostics.ProcessStartInfo
    $info.FileName = $File
    $info.Arguments = (@($Arguments) | ForEach-Object { ConvertTo-Argument $_ }) -join ' '
    $info.WorkingDirectory = $Directory
    $info.UseShellExecute = $false
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    foreach ($name in 'CLORRAINE_TOOLCHAIN', 'CLORRAINE_FS_UAE', 'CLORRAINE_KICKSTART',
            'CLORRAINE_INSTALL_LIB', 'CLORRAINE_EMULATOR_TIMEOUT_SECONDS') {
        if ($info.EnvironmentVariables.ContainsKey($name)) { $info.EnvironmentVariables.Remove($name) }
    }
    $process = [Diagnostics.Process]::Start($info)
    $process.StandardInput.Close()
    $out = $process.StandardOutput.ReadToEndAsync()
    $err = $process.StandardError.ReadToEndAsync()
    $process.WaitForExit()
    return [pscustomobject]@{ Code = $process.ExitCode; Out = $out.Result; Err = $err.Result }
}

# Runs the VS Code CLI with Arguments the way the installer does: a child
# PowerShell loads the installer's functions, finds VS Code with Find-VSCode,
# and runs it through Invoke-Editor, which starts the editor directly rather
# than through cmd.exe. Exit code 3 means no VS Code was found, 4 an
# unexpected launcher; with no Arguments it only looks for VS Code.
function Invoke-EditorThroughInstaller([string]$Installer, [string[]]$Arguments) {
    $quoted = ($Arguments | ForEach-Object { "'" + $_.Replace("'", "''") + "'" }) -join ', '
    $script = "`$env:CLORRAINE_INSTALL_LIB = '1'; . '" + $Installer.Replace("'", "''") + "'; " +
        "`$editor = Find-VSCode; if (-not `$editor) { exit 3 }; " +
        "if (@($quoted).Count -eq 0) { exit 0 }; " +
        "`$result = Invoke-Editor `$editor @($quoted); if (`$null -eq `$result) { exit 4 }; " +
        "[Console]::Out.Write(`$result.Out); exit `$result.Code"
    $powershell = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
    return Invoke-Child $powershell @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', $script) (Get-Location).ProviderPath
}

# Creates a folder only this user, SYSTEM, and Administrators can open.
function New-PrivateFolder([string]$Path) {
    $security = New-Object Security.AccessControl.DirectorySecurity
    $security.SetAccessRuleProtection($true, $false)
    $inherit = [Security.AccessControl.InheritanceFlags]'ContainerInherit, ObjectInherit'
    foreach ($sid in [Security.Principal.WindowsIdentity]::GetCurrent().User.Value, 'S-1-5-18', 'S-1-5-32-544') {
        $principal = New-Object Security.Principal.SecurityIdentifier $sid
        $security.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule($principal, 'FullControl', $inherit, 'None', 'Allow')))
    }
    [void][IO.Directory]::CreateDirectory($Path, $security)
}

function Assert-NoEmulator([string]$Step) {
    if (@(Get-Process -Name 'fs-uae' -ErrorAction SilentlyContinue).Count -ne 0) {
        Stop-Acceptance 1 "$Step left an FS-UAE process"
    }
}

# --- Inputs ------------------------------------------------------------------

$build = [int](Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').CurrentBuildNumber
$Candidate = [IO.Path]::GetFullPath($Candidate)
$Kickstart = [IO.Path]::GetFullPath($Kickstart)
$Kickstart13 = [IO.Path]::GetFullPath($Kickstart13)
$Output = [IO.Path]::GetFullPath($Output)
if (-not (Test-Path -LiteralPath $Candidate -PathType Container)) { Stop-Acceptance 2 "missing candidate folder $Candidate" }
$zips = @(Get-ChildItem -LiteralPath $Candidate -File -Filter 'clorraine-*-x86_64-windows.zip')
if ($zips.Count -ne 1) { Stop-Acceptance 2 "the candidate must hold exactly one Windows zip: $Candidate" }
$zipName = $zips[0].Name
$version = $zipName.Substring('clorraine-'.Length, $zipName.Length - 'clorraine-'.Length - '-x86_64-windows.zip'.Length)
foreach ($name in $zipName, 'install.ps1', 'SHA256SUMS') {
    if (-not (Test-Path -LiteralPath (Join-Path $Candidate $name) -PathType Leaf)) { Stop-Acceptance 2 "missing $name in $Candidate" }
}
if ($PublishRun -notmatch '^[0-9]+$') { Stop-Acceptance 2 '-PublishRun must be the publish-vscode run ID' }
if ($PublishSha256 -cnotmatch '^[0-9a-f]{64}$') { Stop-Acceptance 2 '-PublishSha256 must be the published VSIX SHA-256' }
if ((Invoke-EditorThroughInstaller (Join-Path $Candidate 'install.ps1') @()).Code -eq 3) {
    Stop-Acceptance 2 'VS Code was not found the way the installer looks for it (code.cmd or code-insiders.cmd)'
}
if (-not (Test-Path -LiteralPath $Kickstart -PathType Leaf)) { Stop-Acceptance 2 "missing Kickstart ROM $Kickstart" }
if (-not (Test-Path -LiteralPath $Kickstart13 -PathType Leaf)) { Stop-Acceptance 2 "missing Kickstart 1.3 ROM $Kickstart13" }
foreach ($name in 'examples\hello\hello.clo') {
    if (-not (Test-Path -LiteralPath (Join-Path $Repo $name) -PathType Leaf)) { Stop-Acceptance 2 "missing $name under $Repo" }
}
foreach ($name in $CorpusNames) {
    if (-not (Test-Path -LiteralPath (Join-Path $Repo "spec\tests\corpus\$name\program.clo") -PathType Leaf)) {
        Stop-Acceptance 2 "missing the $name corpus program under $Repo"
    }
}
Assert-NoEmulator 'an earlier run'

# --- Private copies ------------------------------------------------------------

$stamp = (Get-Date).ToUniversalTime().ToString('yyyyMMddTHHmmssZ')
$out = Join-Path (Split-Path -Parent $Output) "acceptance-$stamp"
New-PrivateFolder $out
$work = Join-Path $out 'work'
foreach ($name in 'prefix', 'appdata', 'tmp', 'run') { [void][IO.Directory]::CreateDirectory((Join-Path $work $name)) }
foreach ($name in $zipName, 'install.ps1', 'SHA256SUMS') {
    Copy-Item -LiteralPath (Join-Path $Candidate $name) -Destination (Join-Path $out $name)
}
$zip = Join-Path $out $zipName
$installer = Join-Path $out 'install.ps1'
$sums = Join-Path $out 'SHA256SUMS'
$listed = @{}
foreach ($line in [IO.File]::ReadAllLines($sums)) {
    if ($line -match '^([0-9a-f]{64}) [ *](.+)$') { $listed[$Matches[2]] = $Matches[1] }
}
foreach ($name in $zipName, 'install.ps1') {
    if (-not $listed.ContainsKey($name)) { Stop-Acceptance 1 "SHA256SUMS does not list $name" }
    if ((Get-Sha256 (Join-Path $out $name)) -ne $listed[$name]) { Stop-Acceptance 1 "$name does not match SHA256SUMS" }
}

$prefix = Join-Path $work 'prefix'
$env:APPDATA = Join-Path $work 'appdata'
$env:TEMP = Join-Path $work 'tmp'
$env:TMP = $env:TEMP
$powershell = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell\v1.0\powershell.exe'
$installArgs = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $installer, '-Archive', $zip,
    '-Checksums', $sums, '-Prefix', $prefix, '-Kickstart', $Kickstart, '-VSCode', '-NoStarter')

# --- Install twice -------------------------------------------------------------

Write-Note 'install the candidate (approve the rc24 UAC prompt if it appears)'
$first = Invoke-Child $powershell ($installArgs + @('-InstallToolchain', '-InstallFsUae')) $work
[IO.File]::WriteAllText((Join-Path $out 'install-1.log'), $first.Out + $first.Err)
if ($first.Code -ne 0) { Stop-Acceptance 1 "the first install exited $($first.Code); see install-1.log" }
if (-not $first.Out.Contains('installed rc24 in')) {
    Stop-Acceptance 2 'rc24 was already registered, so this run did not install it; uninstall amiga-gcc under Settings > Apps for the clean-install acceptance'
}
# The elevated step made the machine-wide folder; only administrators may own it.
$adminRoot = Join-Path ([Environment]::GetFolderPath('CommonApplicationData')) 'Clorraine'
$adminOwner = (Get-Acl -LiteralPath $adminRoot).GetOwner([Security.Principal.SecurityIdentifier]).Value
if ($adminOwner -ne 'S-1-5-32-544') { Stop-Acceptance 1 "$adminRoot is owned by $adminOwner, not Administrators" }
$cli = Join-Path $prefix 'current\bin\clorraine.exe'
$reported = (Invoke-Child $cli @('--version') $work).Out.Trim()
if ($reported -ne "clorraine $version") { Stop-Acceptance 1 "installed version '$reported' is not clorraine $version" }

Write-Note 'install the same candidate again; it must reuse rc24'
$second = Invoke-Child $powershell ($installArgs + @('-NoHello')) $work
[IO.File]::WriteAllText((Join-Path $out 'install-2.log'), $second.Out + $second.Err)
if ($second.Code -ne 0) { Stop-Acceptance 1 "the second install exited $($second.Code); see install-2.log" }
$reused = $second.Out.Contains('using the installed rc24 toolchain in') -and -not $second.Out.Contains('installed rc24 in')

# The installer verified the rc24 setup and the FS-UAE zip against its pins
# before using them, so the record carries those pins once the registration
# and the configured emulator show which ones were used. The pins are read
# from the installer's text; none of its code runs here.
$installerText = [IO.File]::ReadAllText($installer)
function Get-Pin([string]$Name) {
    $match = [regex]::Match($installerText, '(?m)^\$script:' + $Name + " = '?([^'\r\n]*)'?\r?$")
    if (-not $match.Success) { Stop-Acceptance 1 "install.ps1 has no $Name pin" }
    return $match.Groups[1].Value
}
$rc24Version = Get-Pin 'Rc24Version'
$base = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64')
try {
    $key = $base.OpenSubKey((Get-Pin 'Rc24UninstallKey'))
    $registered = if ($null -ne $key) { try { [string]$key.GetValue('DisplayVersion') } finally { $key.Dispose() } } else { '' }
} finally { $base.Dispose() }
if ($registered -ne $rc24Version) { Stop-Acceptance 1 "rc24 $rc24Version is not registered after the install" }
$configured = ''
$configFile = Join-Path $env:APPDATA 'clorraine\config'
if (Test-Path -LiteralPath $configFile -PathType Leaf) {
    foreach ($line in [IO.File]::ReadAllLines($configFile, [Text.Encoding]::UTF8)) {
        if ($line.StartsWith('fs-uae=')) { $configured = $line.Substring('fs-uae='.Length) }
    }
}
if (-not $configured) { Stop-Acceptance 1 'the install did not configure FS-UAE' }
$fsUaeExe = [IO.Path]::GetFullPath($configured)
$downloaded = [IO.Path]::GetFullPath((Join-Path $prefix ('fs-uae\3.2.35\' + (Get-Pin 'FsUaeExe'))))
$fsInfo = [Diagnostics.FileVersionInfo]::GetVersionInfo($fsUaeExe)
$fsUae = [ordered]@{ version = "$($fsInfo.FileMajorPart).$($fsInfo.FileMinorPart).$($fsInfo.FileBuildPart)" }
if ($fsUaeExe -ieq $downloaded) {
    $fsUae.source = 'downloaded'; $fsUae.sha256 = Get-Pin 'FsUaeSha256'; $fsUae.bytes = [long](Get-Pin 'FsUaeBytes')
} else {
    $fsUae.source = 'existing'
}

# --- PC hello --------------------------------------------------------------------

Write-Note 'run the PC hello with GCC'
$run = Join-Path $work 'run'
$helloSource = Join-Path $Repo 'examples\hello\hello.clo'
$gcc = if ($env:CLORRAINE_CC) { $env:CLORRAINE_CC } else { (Get-Command gcc.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source }
if (-not $gcc) { Stop-Acceptance 1 'the PC hello needs GCC on PATH or CLORRAINE_CC' }
$compiler = ((Invoke-Child $gcc @('--version') $run).Out -split "`n")[0].Trim()
$hostRun = Invoke-Child $cli @('run', $helloSource) $run
[IO.File]::WriteAllText((Join-Path $out 'host-hello.txt'), $hostRun.Out + $hostRun.Err)
$hostResult = if ($hostRun.Code -eq 0 -and $hostRun.Out.Replace("`r", '').Trim() -ceq $Hello) { 'ok' } else { 'failed' }

# --- FS-UAE matrix ---------------------------------------------------------------

function Invoke-Guest([string]$Name, [string]$CompileProfile, [string]$Source, [string]$Expected) {
    Write-Note "run $Name on $CompileProfile in FS-UAE"
    # hosted-amiga-13 boots the A500 with the Kickstart 1.3 ROM; the remembered
    # Kickstart 3.1 ROM is the A1200's.
    $arguments = @('run', '--profile', $CompileProfile, '--emulator')
    if ($CompileProfile -eq 'hosted-amiga-13') { $arguments += @('--kickstart13', $Kickstart13) }
    $result = Invoke-Child $cli ($arguments + @($Source)) $run
    $text = Join-Path $out "$Name.txt"
    [IO.File]::WriteAllText($text, $result.Out)
    [IO.File]::AppendAllText((Join-Path $out 'fs-uae.log'), $result.Err)
    if ($result.Code -ne 0) { Stop-Acceptance 1 "$Name exited $($result.Code): $($result.Err)" }
    $want = [IO.File]::ReadAllText($Expected).Replace("`r", '')
    if ($result.Out.Replace("`r", '') -cne $want) { Stop-Acceptance 1 "$Name output does not match $Expected" }
    Assert-NoEmulator $Name
    return Get-NormalizedSha256 $text
}

$helloExpected = Join-Path $out 'hello.expected'
[IO.File]::WriteAllText($helloExpected, "$Hello`n")
[void](Invoke-Guest 'hello' 'hosted-amiga' $helloSource $helloExpected)
$guestOutput = [IO.File]::ReadAllText((Join-Path $out 'hello.txt')).Replace("`r", '').TrimEnd("`n")
$corpus = New-Object Collections.ArrayList
foreach ($name in $CorpusNames) {
    $dir = Join-Path $Repo "spec\tests\corpus\$name"
    $sha = Invoke-Guest $name 'hosted-amiga' (Join-Path $dir 'program.clo') (Join-Path $dir 'expected-output.txt')
    [void]$corpus.Add([ordered]@{ name = $name; profile = 'hosted-amiga'; status = 'ok'; output_sha256 = $sha })
}
$dir = Join-Path $Repo 'spec\tests\corpus\file-copier'
$sha = Invoke-Guest 'file-copier-a500' 'hosted-amiga-13' (Join-Path $dir 'program.clo') (Join-Path $dir 'expected-output.txt')
[void]$corpus.Add([ordered]@{ name = 'file-copier'; profile = 'hosted-amiga-13'; status = 'ok'; output_sha256 = $sha })

Write-Note 'run the return-1 negative'
$negativeSource = Join-Path $work 'return-one.clo'
[IO.File]::WriteAllText($negativeSource, "module return_one;`nfunc main(): i32 {`n    return 1;`n}`n")
$negative = Invoke-Child $cli @('run', '--profile', 'hosted-amiga', '--emulator', $negativeSource) $run
[IO.File]::AppendAllText((Join-Path $out 'fs-uae.log'), $negative.Err)
if ($negative.Code -eq 0) { Stop-Acceptance 1 'the return-1 negative passed' }
if (-not $negative.Err.Contains('exited with code 1')) { Stop-Acceptance 1 'the negative did not report code 1' }
$retained = [regex]::Matches($negative.Err, "retained at '([^']*)'") | Select-Object -Last 1
if ($null -eq $retained) { Stop-Acceptance 1 'the negative did not retain its run' }
$retainedPath = $retained.Groups[1].Value
if (-not [IO.Path]::GetFullPath($retainedPath).StartsWith($work + '\', [StringComparison]::OrdinalIgnoreCase)) {
    Stop-Acceptance 1 "the retained run is outside the private work tree: $retainedPath"
}
$rc = [IO.File]::ReadAllText((Join-Path $retainedPath 'drive\clorraine-rc.txt')).Trim()
if ($rc -ne '1') { Stop-Acceptance 1 'the negative did not record rc 1' }
if (Test-Path -LiteralPath (Join-Path $retainedPath 'drive\clorraine-status.txt')) { Stop-Acceptance 1 'the negative wrote a success status' }
Assert-NoEmulator 'the negative'

# --- Evidence --------------------------------------------------------------------

# The installer took the extension from the Marketplace; VS Code lists it with
# its version, run the same way the installer runs it.
$listing = Invoke-EditorThroughInstaller $installer @('--list-extensions', '--show-versions')
$extensionLine = @($listing.Out -split "`r?`n" | Where-Object { $_.Trim() -like 'openlorraine.clorraine@*' }) | Select-Object -First 1
$extensionVersion = if ($extensionLine) { $extensionLine.Trim().Substring('openlorraine.clorraine@'.Length) } else { '' }
# Under UAC an administrator's unelevated token still lists Administrators,
# as a deny-only group, so the whole group list decides, not the token's role.
$groups = Invoke-Child (Join-Path ([Environment]::SystemDirectory) 'whoami.exe') @('/groups', '/fo', 'csv', '/nh') $work
if ($groups.Code -ne 0) { Stop-Acceptance 1 'whoami /groups failed' }
$standard = -not $groups.Out.Contains('"S-1-5-32-544"')
function Read-Confirmation([string]$Question) {
    # Nobody can answer when the console is redirected; pass the switches.
    if ([Console]::IsInputRedirected -or [Console]::IsOutputRedirected) { return $false }
    return (Read-Host "$Question [y/N]") -match '^(y|yes)$'
}
if (-not $UacConfirmed) { $UacConfirmed = Read-Confirmation 'Did a UAC prompt for the rc24 setup appear during this run, and did an administrator approve it?' }
if (-not $EditorConfirmed) { $EditorConfirmed = Read-Confirmation 'Did Run in FS-UAE from VS Code build and run a project with an imported file, refuse a dirty dependency, and show a diagnostic?' }
$sha = [Security.Cryptography.SHA256]::Create()
try { $helloHash = (($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($guestOutput)) | ForEach-Object { $_.ToString('x2') }) -join '') } finally { $sha.Dispose() }
$record = [ordered]@{
    version = $version
    platform = 'windows'
    architecture = 'x86_64'
    os_build = $build
    archive = [ordered]@{ name = $zipName; sha256 = (Get-Sha256 $zip); bytes = (Get-Item -LiteralPath $zip).Length }
    installer = [ordered]@{ name = 'install.ps1'; sha256 = (Get-Sha256 $installer) }
    extension = [ordered]@{ id = 'openlorraine.clorraine'; version = $extensionVersion; publish_run = $PublishRun; vsix_sha256 = $PublishSha256 }
    toolchain = [ordered]@{ tag = "v$rc24Version"; sha256 = (Get-Pin 'Rc24Sha256'); bytes = [long](Get-Pin 'Rc24Bytes') }
    kickstart = [ordered]@{ name = (Split-Path -Leaf $Kickstart); sha256 = (Get-Sha256 $Kickstart) }
    fs_uae = $fsUae
    guest = [ordered]@{ status = 'ok'; rc = 0; output = $guestOutput; output_sha256 = $helloHash }
    negative = [ordered]@{ status = 'failed'; rc = $negative.Code }
    corpus = @($corpus)
    host_hello = [ordered]@{ compiler = $compiler; result = $hostResult }
    existing_registration = $(if ($reused) { 'reused' } else { 'not-reused' })
    standard_account = $(if ($standard) { 'installed' } else { 'administrator' })
    manual = [ordered]@{ uac_prompt_seen = [bool]$UacConfirmed; editor_build_run = [bool]$EditorConfirmed }
    timestamp = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
}
$json = $record | ConvertTo-Json -Depth 6
[IO.File]::WriteAllText($Output, $json + "`n", (New-Object Text.UTF8Encoding $false))
Write-Note "wrote $Output (raw output in $out)"
$missing = @()
if ($hostResult -ne 'ok') { $missing += 'the PC hello did not print the hello line' }
if ($compiler -notmatch 'gcc') { $missing += "the PC hello compiler is not GCC: $compiler" }
if ($build -lt 22000) { $missing += "Windows build $build is older than Windows 11" }
if ($fsUae.source -eq 'downloaded' -and $fsUae.version -ne '3.2.35') { $missing += "the downloaded FS-UAE reports $($fsUae.version), not 3.2.35" }
if ($extensionVersion -ne $version) { $missing += "VS Code lists openlorraine.clorraine '$extensionVersion', not $version; see install-1.log and install-2.log" }
if (-not $reused) { $missing += 'the second install did not reuse rc24' }
if (-not $standard) { $missing += 'the account is an administrator, not a standard account' }
if (-not $UacConfirmed) { $missing += 'the UAC prompt was not confirmed' }
if (-not $EditorConfirmed) { $missing += 'the VS Code Build/Run was not confirmed' }
if ($missing.Count -gt 0) {
    foreach ($item in $missing) { [Console]::Error.WriteLine("acceptance: not held: $item") }
    exit 1
}
exit 0
