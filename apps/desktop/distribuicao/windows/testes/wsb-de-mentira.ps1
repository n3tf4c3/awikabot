# Um `wsb` de mentira para o teste da regra do Sandbox aberto (Get-SandboxAberto, em comum.ps1):
# responde como o do aplicativo do Windows Sandbox, sem abrir nem fechar Sandbox nenhum. Só
# responde aos pedidos que os scripts fazem.
#
# A pasta vem em AWIKA_WSB_DE_MENTIRA. Nela, `lista.txt` é o que `list --raw` escreve e
# `codigo.txt`, o código com que ele sai. Um arquivo vazio `falhar-ao-parar` faz o `stop` sair com
# erro. Cada chamada é anotada em `chamadas.log`, e a pasta de onde ela partiu, em `pastas.log`: o
# de verdade sobe o processo de fundo do Sandbox, que herda essa pasta e a segura.
$ErrorActionPreference = 'Stop'
$estado = $env:AWIKA_WSB_DE_MENTIRA
if (-not $estado -or -not (Test-Path $estado)) { 'wsb de mentira: falta a pasta de estado'; exit 2 }
Add-Content -LiteralPath (Join-Path $estado 'chamadas.log') -Value ($args -join ' ') -Encoding UTF8
Add-Content -LiteralPath (Join-Path $estado 'pastas.log') -Value (Get-Location).ProviderPath -Encoding UTF8
$linha = [string[]]$args

if ($linha.Count -eq 2 -and $linha[0] -eq 'list' -and $linha[1] -eq '--raw') {
    Get-Content -Raw -LiteralPath (Join-Path $estado 'lista.txt')
    $codigo = [int](Get-Content -Raw -LiteralPath (Join-Path $estado 'codigo.txt')).Trim()
    exit $codigo
}
# Como o de verdade: o `stop` só aceita um id no formato de GUID, e parar um que já parou sai com 0.
if ($linha.Count -eq 3 -and $linha[0] -eq 'stop' -and $linha[1] -eq '--id') {
    if ($linha[2] -notmatch '^[0-9A-Fa-f]{8}-([0-9A-Fa-f]{4}-){3}[0-9A-Fa-f]{12}$') { "Cannot parse argument '$($linha[2])' for option '--id'"; exit 1 }
    if (Test-Path (Join-Path $estado 'falhar-ao-parar')) { 'wsb de mentira: o Sandbox nao parou'; exit 1 }
    exit 0
}
"wsb de mentira: pedido que os scripts nao deveriam fazer: $($linha -join ' ')"
exit 2
