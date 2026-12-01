# Downloads CPU whisper.cpp and Piper into the Tauri resources folder.
# Speech-to-text stays on the CPU so it does not share the 12 GB card with chat or ComfyUI.
# CUDA 12.4 whisper builds do not match the CUDA 13.5 llama-server used for this GPU.
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$WhisperDest = Join-Path $Root "src-tauri\resources\whisper"
$PiperDest = Join-Path $Root "src-tauri\resources\piper"
$AudioDest = Join-Path $Root "src-tauri\resources\audiocpp"
New-Item -ItemType Directory -Force -Path $WhisperDest | Out-Null
New-Item -ItemType Directory -Force -Path $PiperDest | Out-Null
New-Item -ItemType Directory -Force -Path $AudioDest | Out-Null

function Save-Url($Url, $Zip) {
    $last = $null
    for ($try = 1; $try -le 4; $try++) {
        try {
            if (Test-Path $Zip) { Remove-Item -Force $Zip }
            Invoke-WebRequest -Uri $Url -OutFile $Zip
            return
        } catch {
            $last = $_
            Write-Host "Download failed (try ${try}): $($_.Exception.Message)"
            Start-Sleep -Seconds (2 * $try)
        }
    }
    throw $last
}

function Expand-Zip($Url, $Dest) {
    $Zip = Join-Path $env:TEMP ([IO.Path]::GetFileName($Url))
    Write-Host "Downloading $Url"
    Save-Url $Url $Zip
    Expand-Archive -Path $Zip -DestinationPath $Dest -Force
}

$WhisperExe = Join-Path $WhisperDest "whisper-cli.exe"
if (-not (Test-Path $WhisperExe)) {
    $Staging = Join-Path $env:TEMP "cllm-whisper"
    if (Test-Path $Staging) { Remove-Item -Recurse -Force $Staging }
    Expand-Zip "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip" $Staging
    Get-ChildItem $Staging -Recurse -File | Where-Object { $_.Extension -in ".exe", ".dll" } | ForEach-Object {
        Copy-Item $_.FullName -Destination (Join-Path $WhisperDest $_.Name) -Force
    }
}

$PiperExe = Join-Path $PiperDest "piper.exe"
if (-not (Test-Path $PiperExe)) {
    $Staging = Join-Path $env:TEMP "cllm-piper"
    if (Test-Path $Staging) { Remove-Item -Recurse -Force $Staging }
    Expand-Zip "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip" $Staging
    $PiperRoot = Get-ChildItem $Staging -Directory -Recurse | Where-Object { Test-Path (Join-Path $_.FullName "piper.exe") } | Select-Object -First 1
    if (-not $PiperRoot) { throw "piper.exe was not in the Piper archive." }
    Copy-Item (Join-Path $PiperRoot.FullName "*") -Destination $PiperDest -Recurse -Force
}

$AudioExe = Join-Path $AudioDest "audiocpp_cli.exe"
if (-not (Test-Path $AudioExe)) {
    $Staging = Join-Path $env:TEMP "cllm-audiocpp"
    if (Test-Path $Staging) { Remove-Item -Recurse -Force $Staging }
    Expand-Zip "https://github.com/0xShug0/audio.cpp/releases/download/v0.9.7/audio-v0.9.7-bin-windows-x64-cpu-portable.zip" $Staging
    Get-ChildItem $Staging -Recurse -File | Where-Object { $_.Extension -in ".exe", ".dll" } | ForEach-Object {
        Copy-Item $_.FullName -Destination (Join-Path $AudioDest $_.Name) -Force
    }
}

if (-not (Test-Path $WhisperExe)) { throw "whisper-cli.exe was not in the whisper.cpp archive." }
if (-not (Test-Path $PiperExe)) { throw "piper.exe was not in the Piper archive." }
if (-not (Test-Path $AudioExe)) { throw "audiocpp_cli.exe was not in the audio.cpp archive." }
Write-Host "Bundled whisper-cli (CPU), piper, and Chatterbox (audiocpp_cli)."
