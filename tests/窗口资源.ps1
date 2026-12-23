param([string]$Exe,[string]$LogDir,[string[]]$Backends=@('gl','dx12','vulkan'),[int]$WarmSeconds=3,[int]$TestSeconds=5)
$ErrorActionPreference='Stop'
$Exe=(Get-Item -LiteralPath $Exe).FullName
$dir=(New-Item -Path $LogDir -ItemType Directory).FullName
$items=@()
foreach($api in $Backends){
  $env:WGPU_BACKEND=$api
  $data=Join-Path $dir "独立工程库_$api"
  $p=Start-Process -FilePath $Exe -WorkingDirectory $dir -ArgumentList ('--data-dir "'+$data+'"') -WindowStyle Hidden -PassThru
  Start-Sleep -Seconds $WarmSeconds
  $p.Refresh()
  if($p.HasExited){$items += [pscustomobject]@{Backend=$api;Exit=$p.ExitCode};continue}
  $title=$p.MainWindowTitle;$clock=[Diagnostics.Stopwatch]::StartNew(); $cpu=$p.TotalProcessorTime.TotalMilliseconds
  Start-Sleep -Seconds $TestSeconds
  $p.Refresh()
  $info=[pscustomobject]@{Backend=$api;Title=$title;ElapsedMs=$clock.ElapsedMilliseconds;IdleCPUms=$p.TotalProcessorTime.TotalMilliseconds-$cpu;RSSmb=[math]::Round($p.WorkingSet64/1MB,1);PrivateMb=[math]::Round($p.PrivateMemorySize64/1MB,1);PeakMb=[math]::Round($p.PeakWorkingSet64/1MB,1)}
  $items+=$info
  $null=$p.CloseMainWindow()
  if(!$p.WaitForExit(4000)){throw "自检进程未关闭 $($p.Id)，请检查。"}
}
ConvertTo-Json -InputObject $items|Set-Content (Join-Path $dir 'idle.json') -Encoding utf8
$items|Format-Table

