#requires -Version 7
# 使用本机已有的发布专用 Windows CNG 密钥。仅导出公钥，不读取或导出私钥。
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$KeyName = 'SmartSchedule-hanxg999-hub-Release-v1'
)
$ErrorActionPreference = 'Stop'
$program = Get-Item -LiteralPath $Exe
$version = $program.VersionInfo.ProductVersion
if ($version -notmatch '^\d+\.\d+\.\d+$' -or $program.Name -ne '智能进度计划.exe') { throw '请指定带有版本信息的正式程序' }
if (!(Test-Path -LiteralPath $OutputDirectory -PathType Container)) { throw '请先建立发布目录' }
$zip = Join-Path $OutputDirectory "SmartSchedule-v$version-update.zip"
$manifest = Join-Path $OutputDirectory 'SmartSchedule-update.json'
if ((Test-Path -LiteralPath $zip) -or (Test-Path -LiteralPath $manifest)) { throw '发布目录已有同名文件' }
$key = [Security.Cryptography.CngKey]::Open($KeyName)
try {
    $pub = [Convert]::ToBase64String($key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob))
    if ($pub -cne [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'src\release_key.txt')).Trim()) { throw '发布公钥不匹配' }
    $archive = [IO.Compression.ZipFile]::Open($zip,[IO.Compression.ZipArchiveMode]::Create)
    try {
        [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,$program.FullName,"智能进度计划_$version/智能进度计划.exe",[IO.Compression.CompressionLevel]::Optimal)
    } finally { $archive.Dispose() }
    $bytes = (Get-Item -LiteralPath $zip).Length
    $sha = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
    $message = [Text.Encoding]::ASCII.GetBytes("SmartSchedule|windows-x64|$version|$bytes|$sha")
    $sign = [Security.Cryptography.ECDsaCng]::new($key)
    try {
        $signature = $sign.SignData($message,[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.DSASignatureFormat]::IeeeP1363FixedFieldConcatenation)
        if (!$sign.VerifyData($message,$signature,[Security.Cryptography.HashAlgorithmName]::SHA256)) {throw '签名自检失败'}
        $data = [ordered]@{version=$version;bytes=$bytes;sha256=$sha;signature=[Convert]::ToBase64String($signature)}
        [IO.File]::WriteAllText($manifest,($data | ConvertTo-Json))
        Get-FileHash -LiteralPath $zip,$manifest | Format-Table Hash,Path -AutoSize
    } finally { $sign.Dispose() }
} finally { $key.Dispose() }
