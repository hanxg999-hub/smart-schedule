#requires -Version 7.0
[CmdletBinding()]
param(
  [string] $OutputDirectory,
  [switch] $Offline,
  [switch] $Check
)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$names = @('PATH','CARGO_HOME','CARGO_TARGET_DIR','CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS','CARGO_NET_OFFLINE','TMP','TEMP')
$prior = @{}
foreach ($n in $names) { $prior[$n] = [System.Environment]::GetEnvironmentVariable($n, 'Process') }
Push-Location -LiteralPath $root
function Invoke-LantuCargo {
  & cargo @args
  if ($LASTEXITCODE -ne 0) { throw "Cargo 失败，退出码 $LASTEXITCODE" }
}
try {
  if ($Offline) { $env:CARGO_NET_OFFLINE = 'true' }
  $localEnv = Join-Path (Split-Path -Parent $root) '澜图进度计划_Rust\构建环境'
  $bundled = Test-Path -LiteralPath "$localEnv\rust\bin\rustc.exe"
  if ($bundled) {
    # 本机的独立 GNU 环境。不写注册表和用户 PATH。GNU dlltool 要求纯英文目标路径。
    $target = Join-Path (Split-Path -Parent $root) '.lantu-target'
    $env:CARGO_TARGET_DIR = $target
    $env:CARGO_HOME = "$localEnv\cargo"
    $toolDir = Join-Path $target 'tools'
    New-Item -ItemType Directory -Path $toolDir -Force | Out-Null
    Get-ChildItem -LiteralPath "$localEnv\mingw64\bin" -File | Where-Object {
      $_.Name -in 'as.exe','dlltool.exe' -or $_.Extension -eq '.dll'
    } | ForEach-Object {
      if (-not (Test-Path -LiteralPath (Join-Path $toolDir $_.Name))) {
        Copy-Item -LiteralPath $_.FullName -Destination $toolDir
      }
    }
    $bin = "$localEnv\rust\lib\rustlib\x86_64-pc-windows-gnu\bin"
    $env:PATH = "$toolDir;$localEnv\rust\bin;$bin;$bin\self-contained;$localEnv\mingw64\bin;$env:PATH"
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = '-C linker-flavor=ld.lld -C linker=rust-lld -C link-self-contained=yes'

  } else {
    $target = Join-Path $root 'target'
    $env:CARGO_TARGET_DIR = $target
  }
  if ($Check) {
    $tempRoot = Join-Path $root 'output'
    New-Item -ItemType Directory -Force -Path $tempRoot | Out-Null
    $env:TMP = $tempRoot
    $env:TEMP = $tempRoot
    Invoke-LantuCargo test --locked --release
    Invoke-LantuCargo clippy --locked --release --all-targets '--' '-D' warnings
  }
  Invoke-LantuCargo build --profile distribution --locked --bin smart-schedule
  if (-not $OutputDirectory) { $OutputDirectory = Join-Path $root ('构建成果\'+(Get-Date -Format 'yyyyMMdd_HHmmss')) }
  New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null
  $dest = Join-Path $OutputDirectory '智能进度计划.exe'
  if (Test-Path -LiteralPath $dest) { throw '输出目录已有同名 EXE，请指定新目录。' }
  Copy-Item -LiteralPath "$target\distribution\smart-schedule.exe" -Destination $dest
  Get-FileHash -LiteralPath $dest -Algorithm SHA256
} finally {
  foreach ($n in $names) { [System.Environment]::SetEnvironmentVariable($n,$prior[$n],'Process') }
  Pop-Location
}
