# いまのソースをビルドして %USERPROFILE%\.project-bridge に置き、アプリを新しい版で起動し直す。
# Claude Code にはこのフォルダの中継コマンドを登録するので、実行すれば最新版が使われる。
#
# 置き場所を AppData にしない理由: Claude のデスクトップアプリから実行すると、AppData への書き込みは
# そのアプリにしか見えない写しに入り、本物が古いまま残るため。
$ErrorActionPreference = 'Stop'

$source = Split-Path $PSScriptRoot
$built = Join-Path $source 'target\release'
$install = Join-Path $env:USERPROFILE '.project-bridge'
$app = Join-Path $install 'project-bridge.exe'
$names = 'project-bridge.exe', 'project-bridge-mcp.exe'

# 依頼を受けられるアプリは 1 つだけなので、開発用のものが動いていると新しい版につながらない
$others = @(Get-Process project-bridge -ErrorAction SilentlyContinue | Where-Object Path -ne $app)
if ($others) {
    throw "別の場所の project-bridge が動いています。トレイの「終了」で終えてから、やり直してください: $($others.Path -join ', ')"
}

Push-Location $source
try {
    cargo build --release
    if ($LASTEXITCODE) { throw 'ビルドに失敗しました。置いてある版はそのままです' }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force $install | Out-Null
# 名前を変えると見分けられなくなるので、先に調べておく
$running = @(Get-Process project-bridge -ErrorAction SilentlyContinue | Where-Object Path -eq $app)

# 動いている exe は上書きできないが、名前は変えられる。Claude Code が使用中の中継コマンドは、
# 名前を変えて残し、使い終わったあとの実行で消す。
# アプリは、置き換えてから止める。先に止めると、その間に呼ばれた中継コマンドが古い版を起動してしまう
Get-ChildItem $install -Filter 'project-bridge*.old' | Remove-Item -Force -ErrorAction SilentlyContinue
foreach ($name in $names) {
    $target = Join-Path $install $name
    if (Test-Path $target) {
        Rename-Item $target "$name.$(Get-Date -Format yyyyMMddHHmmssfff).old"
    }
    Copy-Item (Join-Path $built $name) $target
}
$running | ForEach-Object {
    Stop-Process -Id $_.Id -Confirm:$false
    $_.WaitForExit()
}
Get-ChildItem $install -Filter 'project-bridge*.old' | Remove-Item -Force -ErrorAction SilentlyContinue

# エクスプローラーに起動させると、このスクリプトを呼んだアプリやターミナルを閉じても終わらない
explorer.exe $app
$deadline = (Get-Date).AddSeconds(20)
while (-not ([IO.Directory]::GetFiles('\\.\pipe\') -match 'project-bridge-v\d')) {
    if ((Get-Date) -gt $deadline) { throw 'アプリを置き換えましたが、起動を確かめられません' }
    Start-Sleep -Milliseconds 300
}
Write-Host "最新版にしました: $install"
Write-Host 'ツールが増減したときは、Claude Code を開き直すと反映されます'
