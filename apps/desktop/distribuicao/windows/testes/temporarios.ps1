# Só as áreas geradas por New-PastaTemporaria para estes dois testes.
function Remove-AreaDeTeste([string]$Pasta) {
    $temporarios = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
    $area = Get-Item -LiteralPath $Pasta -Force -ErrorAction Stop
    if (-not $area.PSIsContainer -or $area.Parent.FullName -ne $temporarios -or
        $area.Name -notmatch '^awikabot-teste-(publicacao|ver-atualizacao)-[a-f0-9]{32}$' -or
        ($area.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Pasta fora da area de teste: $Pasta"
    }
    # O Windows pode manter um arquivo ocupado por um instante depois que o filho sai.
    for ($tentativa = 0; ; $tentativa++) {
        try {
            Remove-Item -LiteralPath $area.FullName -Recurse -Force -Confirm:$false -ErrorAction Stop
            return
        } catch {
            if ($tentativa -ge 5) { throw "Falha ao limpar $Pasta. $_" }
            Start-Sleep -Milliseconds 100
        }
    }
}
