# Teste do que a conferência depois de publicar (ver-atualizacao.ps1) decide sem o Sandbox: o
# julgamento do histórico, de quem a evidência diz que foram os cliques, as recusas da versão
# anterior, que o QA também usa, e qual é a última versão pública quando a lista de releases não
# cabe numa página. Da regra que diz se há um Windows Sandbox aberto e de como ele é fechado, que
# esta conferência e o QA usam, com um `wsb` de mentira, e de que pasta partem o `wsb` e a janela
# do Sandbox. E da guarda que abre os dois roteiros de
# dentro do Sandbox, o desta conferência e o do QA: eles começam por ela, e ela para fora da conta
# do Sandbox.
#
#   powershell -ExecutionPolicy Bypass -File apps/desktop/distribuicao/windows/testes/testar-ver-atualizacao.ps1
#
# O histórico que o Sandbox anotaria é escrito aqui e passa pelo mesmo JSON: primeiro a
# atualização inteira, depois um defeito por vez, e têm de falhar aquele passo e os que dependem
# dele. As recusas da versão anterior rodam contra uma pasta temporária, com um instalador de
# mentira. Nada é instalado, e o Sandbox não abre. Faz parte das conferências do candidato.
. (Join-Path $PSScriptRoot '..\comum.ps1')
. (Join-Path $PSScriptRoot 'temporarios.ps1')

$de = '0.0.1'
$para = '0.0.2'
$pacote = "awikabot-$para-windows-x64.exe"
$publicado = [pscustomobject]@{ versao = $para; arquivo = $pacote; tamanho = 6000; sha256 = 'a' * 64 }

# Um estado como o Sandbox o anota, lido de volta do JSON. `$processo` nulo é o app fechado.
# `$consulta` nula é o app sem arquivo de preferências; 'sem data', o arquivo sem a data da consulta.
function Estado([string]$executavel, [string]$registro, $processo, $consulta, $pacotes = @()) {
    $preferencias = $null
    if ($consulta -eq 'sem data') { $preferencias = [ordered]@{ avisar_de_versao_nova = $true; ultima_consulta_s = $null } }
    elseif ($consulta) { $preferencias = [ordered]@{ avisar_de_versao_nova = $true; ultima_consulta_s = $consulta } }
    $estado = [ordered]@{
        versao_do_executavel = $executavel; versao_no_registro = $registro; app_aberto = [bool]$processo; processo = $processo
        instalador_rodando = $false; pacotes = @($pacotes); preferencias = $preferencias
    }
    return (ConvertTo-Json -InputObject $estado -Compress -Depth 5) | ConvertFrom-Json
}
function Pacote([string]$nome, $tamanho, $hash) { return [ordered]@{ nome = $nome; tamanho = $tamanho; sha256 = $hash } }
function Instalacao([scriptblock]$mudanca) {
    $instalacao = [pscustomobject]@{ instalador_conferido = $true; codigo_do_instalador = 0; versao_instalada = $de; janela = $true; processo = 100; erro = $null }
    if ($mudanca) { & $mudanca $instalacao }
    return $instalacao
}
$chegando = Pacote "$pacote.part" $null $null
$baixado = Pacote $pacote 6000 ('a' * 64)
# A atualização inteira, como foi vista com a 0.1.1: abre, consulta, baixa, troca, reabre, apaga o pacote.
function Historico([hashtable]$com = @{}) {
    $consulta = if ($com.ContainsKey('consulta')) { $com.consulta } else { 1795580999 }
    $noDisco = if ($com.ContainsKey('pacote')) { $com.pacote } else { $baixado }
    $registroNovo = if ($com.ContainsKey('registro')) { $com.registro } else { $para }
    $executavelNovo = if ($com.ContainsKey('executavel')) { $com.executavel } else { $para }
    $processoNovo = if ($com.ContainsKey('processo')) { $com.processo } else { 200 }
    $noFim = if ($com.ContainsKey('sobra')) { @($com.sobra) } else { @() }
    return @(
        (Estado $de $de 100 $null),
        (Estado $de $de 100 $consulta),
        (Estado $de $de 100 $consulta @($chegando)),
        (Estado $de $de 100 $consulta @($noDisco)),
        (Estado $de $de $null $consulta @($noDisco)),
        (Estado $executavelNovo $registroNovo $processoNovo $consulta @($noDisco)),
        (Estado $executavelNovo $registroNovo $processoNovo $consulta $noFim)
    )
}

$falhas = New-Object System.Collections.ArrayList
$casos = 0
function Anotar-Caso([string]$nome, [string[]]$motivos) {
    $script:casos++
    if ($motivos.Count -eq 0) { "PASSOU  $nome" } else { "FALHOU  ${nome}: $($motivos -join '; ')"; [void]$falhas.Add("$nome ($($motivos -join '; '))") }
}
# Os passos têm de sair aprovados e reprovados nesta ordem (1 e 0), e o detalhe de um reprovado, trazer o trecho.
function Esperar-Passos([string]$nome, $passos, [string]$padrao, [string]$trecho = '') {
    $motivos = @()
    $visto = (@($passos) | ForEach-Object { if ($_.ok) { '1' } else { '0' } }) -join ''
    if ($visto -ne $padrao) { $motivos += "os passos sairam $visto, e nao $padrao" }
    $detalhes = (@($passos) | ForEach-Object { $_.detalhe }) -join ' | '
    if ($trecho -and $detalhes.IndexOf($trecho, [StringComparison]::Ordinal) -lt 0) { $motivos += "nenhum detalhe traz '$trecho' ($detalhes)" }
    if (@(@($passos) | Where-Object { $_.ok -and $_.detalhe }).Count -gt 0) { $motivos += 'passo aprovado com detalhe de falha' }
    Anotar-Caso $nome $motivos
}
function Julgar($instalacao, $estados, [bool]$soAteAConsulta = $false) {
    return @(Get-PassosDaAtualizacao $instalacao $estados $de $para $publicado $soAteAConsulta)
}
function Esperar-Recusa([string]$nome, [string]$trecho, [scriptblock]$tentativa) {
    $motivos = @()
    try { & $tentativa | Out-Null; $motivos += 'nao recusou' }
    catch { if ("$_".IndexOf($trecho, [StringComparison]::Ordinal) -lt 0) { $motivos += "recusou por outro motivo: $_" } }
    Anotar-Caso $nome $motivos
}

$area = New-PastaTemporaria 'teste-ver-atualizacao'
try {
    $bloqueada = New-PastaTemporaria 'teste-ver-atualizacao'
    try {
        $arquivoAberto = [IO.File]::Create((Join-Path $bloqueada 'ocupado'))
        try {
            Esperar-Recusa 'limpeza: arquivo ocupado acusa erro' 'Falha ao limpar' { Remove-AreaDeTeste $bloqueada }
        } finally { $arquivoAberto.Dispose() }
    } finally { Remove-AreaDeTeste $bloqueada }
    if (Test-Path -LiteralPath $bloqueada) { throw 'A pasta liberada ficou para tras' }

    # --- O julgamento do histórico ---
    Esperar-Passos 'a atualizacao inteira' (Julgar (Instalacao) (Historico)) '111111'
    Esperar-Passos 'so ate a consulta: dois passos, e passam' (Julgar (Instalacao) (Historico | Select-Object -First 2) $true) '11'
    Esperar-Passos 'so ate a consulta, sem consulta' (Julgar (Instalacao) (Historico | Select-Object -First 1) $true) '10' 'nao registraram a consulta'
    Esperar-Passos 'historico vazio' (Julgar (Instalacao) @()) '100000' 'nao registraram a consulta'

    Esperar-Passos 'o Sandbox nao disse como foi a instalacao' (Julgar $null (Historico)) '011111' 'nao disse como foi a instalacao'
    Esperar-Passos 'o roteiro de dentro parou num erro' (Julgar (Instalacao { param($i) $i.erro = 'bloqueado pelo Windows' }) (Historico)) '011111' 'bloqueado pelo Windows'
    Esperar-Passos 'instalador que nao e o do manifesto' (Julgar (Instalacao { param($i) $i.instalador_conferido = $false }) (Historico)) '011111' 'nao e o do manifesto'
    Esperar-Passos 'instalador que saiu com erro' (Julgar (Instalacao { param($i) $i.codigo_do_instalador = 5 }) (Historico)) '011111' 'saiu com o codigo 5'
    Esperar-Passos 'outra versao instalada na partida' (Julgar (Instalacao { param($i) $i.versao_instalada = $para }) (Historico)) '011111' "versao instalada: $para"
    Esperar-Passos 'a janela nao apareceu' (Julgar (Instalacao { param($i) $i.janela = $false }) (Historico)) '011111' 'a janela do app nao apareceu'

    Esperar-Passos 'sem consulta registrada' (Julgar (Instalacao) (Historico @{ consulta = $null })) '100000' 'nao registraram a consulta'
    Esperar-Passos 'preferencias gravadas sem a data da consulta' (Julgar (Instalacao) (Historico @{ consulta = 'sem data' })) '100000' 'nao registraram a consulta'
    Esperar-Passos 'consulta registrada so depois da troca'(Julgar (Instalacao) @((Estado $de $de 100 $null @($baixado)), (Estado $para $para 200 1795580999))) '100000'
    Esperar-Passos 'pacote que ficou pela metade' (Julgar (Instalacao) (Historico @{ pacote = $chegando })) '110000' 'nao apareceu na pasta'
    Esperar-Passos 'pacote com outro tamanho' (Julgar (Instalacao) (Historico @{ pacote = (Pacote $pacote 5999 ('a' * 64)) })) '110000' 'tem 5999 bytes'
    Esperar-Passos 'pacote com outro hash' (Julgar (Instalacao) (Historico @{ pacote = (Pacote $pacote 6000 ('b' * 64)) })) '110000' ('hash ' + ('b' * 64))
    Esperar-Passos 'pacote de outra versao' (Julgar (Instalacao) (Historico @{ pacote = (Pacote "awikabot-$de-windows-x64.exe" 6000 ('a' * 64)) })) '110000' 'nao apareceu na pasta'
    Esperar-Passos 'pacote visto so antes da consulta' (Julgar (Instalacao) @((Estado $de $de 100 $null @($baixado)), (Estado $de $de 100 1795580999), (Estado $para $para 200 1795580999))) '110000'
    Esperar-Passos 'o executavel nao mudou' (Julgar (Instalacao) (Historico @{ executavel = $de })) '111000' "executavel na $de e registro na $para"
    Esperar-Passos 'o registro nao mudou' (Julgar (Instalacao) (Historico @{ registro = $de })) '111000' "executavel na $para e registro na $de"
    Esperar-Passos 'o app nao reabriu' (Julgar (Instalacao) (Historico @{ processo = $null })) '111100' 'nao foi visto aberto depois da troca'
    Esperar-Passos 'o processo e o mesmo de antes' (Julgar (Instalacao) (Historico @{ processo = 100 })) '111100' 'o processo e o mesmo de antes'
    Esperar-Passos 'o pacote continuou no disco' (Julgar (Instalacao) (Historico @{ sobra = $baixado })) '111110' 'o pacote continuou'
    Esperar-Passos 'passo que depende de outro nao visto diz isso' (Julgar (Instalacao) (Historico @{ consulta = $null })) '100000' 'so vale depois do passo anterior'

    # --- De quem foram os cliques ---
    # As anotações como o roteiro de dentro as escreve, lidas de volta do JSON.
    function Roteiro([string[]]$anotacoes) {
        return @($anotacoes | ForEach-Object { (ConvertTo-Json -InputObject ([ordered]@{ quando = '2026-01-01T00:00:00Z'; o_que = $_ }) -Compress) | ConvertFrom-Json })
    }
    function Esperar-Cliques([string]$nome, [string]$esperado, $visto) {
        $motivos = @()
        if ([string]$visto -cne $esperado) { $motivos += "saiu '$visto', e nao '$esperado'" }
        Anotar-Caso $nome $motivos
    }
    $captura = 'captura 1-aviso.png (980x680)'
    $noLugar = 'no lugar do botao, depois da consulta: comum'
    $cliqueEmBaixar = 'clique em Baixar, em (490, 512) da janela de 980x680, escala 1'
    $cliqueEmInstalar = 'clique em Instalar e reabrir, em (490, 512) da janela de 980x680, escala 1'
    $outraTentativa = 'nada chegou em um minuto: outro clique em Baixar'
    $semBotao = 'nao ha botao de baixar onde o roteiro esperava: o clique fica para uma pessoa'
    $doRoteiro = 'do roteiro de dentro do Sandbox, por coordenada'
    $soBaixar = 'o roteiro de dentro so clicou em Baixar; Instalar e reabrir ficou para uma pessoa'
    $soInstalar = 'o roteiro de dentro so clicou em Instalar e reabrir; Baixar ficou para uma pessoa'
    $nenhumDoRoteiro = 'o roteiro de dentro nao clicou; os cliques ficaram para uma pessoa'

    Esperar-Cliques 'cliques: a rodada parou na consulta' 'nenhum: a rodada parou na consulta' (Get-AutoriaDosCliques (Roteiro $captura, $noLugar) $false $true)
    Esperar-Cliques 'cliques: sem -Clicar, sao de uma pessoa' 'de uma pessoa, no painel do app' (Get-AutoriaDosCliques (Roteiro $captura, $noLugar) $false $false)
    Esperar-Cliques 'cliques: o roteiro clicou nos dois botoes' $doRoteiro (Get-AutoriaDosCliques (Roteiro $captura, $noLugar, $cliqueEmBaixar, $cliqueEmInstalar) $true $false)
    Esperar-Cliques 'cliques: Baixar repetido e depois Instalar e reabrir' $doRoteiro (Get-AutoriaDosCliques (Roteiro $cliqueEmBaixar, $outraTentativa, $cliqueEmBaixar, $cliqueEmInstalar) $true $false)
    Esperar-Cliques 'cliques: Baixar repetido nao vale por Instalar e reabrir' $soBaixar (Get-AutoriaDosCliques (Roteiro $captura, $cliqueEmBaixar, $outraTentativa, $cliqueEmBaixar) $true $false)
    Esperar-Cliques 'cliques: o roteiro so mandou instalar' $soInstalar (Get-AutoriaDosCliques (Roteiro $captura, $semBotao, $cliqueEmInstalar, $cliqueEmInstalar) $true $false)
    Esperar-Cliques 'cliques: anotacao que so fala de clique nao e clique' $nenhumDoRoteiro (Get-AutoriaDosCliques (Roteiro $captura, $noLugar, $semBotao, $outraTentativa) $true $false)
    Esperar-Cliques 'cliques: o roteiro nao voltou' $nenhumDoRoteiro (Get-AutoriaDosCliques @() $true $false)

    # --- As recusas da versão anterior ---
    $numero = 0
    function Montar-Anterior([string]$versao = $de, [scriptblock]$defeito) {
        $script:numero++
        $pasta = Join-Path $area "anterior-$script:numero"
        New-Item -ItemType Directory -Force $pasta | Out-Null
        $instalador = Join-Path $pasta "awikabot-$versao-windows-x64.exe"
        Write-TextoSemBom $instalador "instalador de mentira $script:numero`n"
        $manifesto = [ordered]@{ versao = $versao; plataforma = 'windows-x64'; arquivo = "awikabot-$versao-windows-x64.exe"; tamanho = (Get-Item $instalador).Length; sha256 = (Get-Sha256 $instalador) }
        if ($defeito) { & $defeito $manifesto $pasta }
        if ($manifesto.Count -gt 0) { Write-TextoSemBom (Join-Path $pasta 'awikabot-desktop-windows-x64.json') ((ConvertTo-Json -InputObject $manifesto) + "`n") }
        return $pasta
    }
    $boa = Montar-Anterior
    $resolvida = Resolve-VersaoAnterior $boa $para $false
    $motivos = @()
    if ($resolvida.Partida.versao -ne $de) { $motivos += "versao de partida: $($resolvida.Partida.versao)" }
    if ($resolvida.Partida.instalador -ne "awikabot-$de-windows-x64.exe") { $motivos += "instalador de partida: $($resolvida.Partida.instalador)" }
    if ($resolvida.Partida.sha256 -ne (Get-Sha256 $resolvida.Instalador)) { $motivos += 'o hash de partida nao e o do instalador' }
    if (-not (Test-Path -LiteralPath $resolvida.Manifesto)) { $motivos += 'o manifesto devolvido nao existe' }
    Anotar-Caso 'versao anterior boa: devolve de onde a rodada parte' $motivos

    Esperar-Recusa 'anterior: sem manifesto' 'falta o manifesto da versao anterior' { Resolve-VersaoAnterior (Montar-Anterior $de { param($m, $p) $m.Clear() }) $para $false }
    Esperar-Recusa 'anterior: versao fora do formato' 'fora do formato x.y.z' { Resolve-VersaoAnterior (Montar-Anterior $de { param($m, $p) $m.versao = '0.0.1-beta' }) $para $false }
    Esperar-Recusa 'anterior: manifesto que aponta para outro arquivo' 'aponta para um arquivo com outro nome' { Resolve-VersaoAnterior (Montar-Anterior $de { param($m, $p) $m.arquivo = '..\outro.exe' }) $para $false }
    Esperar-Recusa 'anterior: a mesma versao' "a versao anterior ($para) tem de ser menor que a do pacote ($para)" { Resolve-VersaoAnterior (Montar-Anterior $para) $para $false }
    Esperar-Recusa 'anterior: versao maior, com o nome que quem chama deu' "tem de ser menor que a ultima versao publica ($para)" { Resolve-VersaoAnterior (Montar-Anterior '0.0.3') $para $false 'a ultima versao publica' }
    Esperar-Recusa 'anterior: sem o instalador' 'falta o instalador da versao anterior' { Resolve-VersaoAnterior (Montar-Anterior $de { param($m, $p) Remove-Item -LiteralPath (Join-Path $p $m.arquivo) }) $para $false }
    Esperar-Recusa 'anterior: instalador trocado' 'nao e o do manifesto dela' { Resolve-VersaoAnterior (Montar-Anterior $de { param($m, $p) Add-Content -LiteralPath (Join-Path $p $m.arquivo) -Value 'x' }) $para $false }
    Esperar-Recusa 'anterior: instalador sem assinatura, com o Smart App Control ligado' 'nao tem assinatura valida' { Resolve-VersaoAnterior (Montar-Anterior) $para $true }

    # --- A última versão pública, com a lista de releases em mais de uma página ---
    # A versão nova é a maior da lista inteira, e a lista vem em páginas. O `gh` é o de mentira:
    # guarda os releases numa pasta temporária, entrega-os em páginas como o GitHub e anota cada
    # pedido. A regra é a do atualizador do app, e os números são lidos de onde ele os lê.
    $gh = Join-Path $PSScriptRoot 'gh-de-mentira.ps1'
    $paginacao = Get-PaginacaoDosReleases
    $prefixo = (Get-DestinoDosReleases).Prefixo
    $listagens = 0
    function Listar-Releases([string]$json) {
        $script:listagens++
        $estado = Join-Path $area "gh-$script:listagens"
        New-Item -ItemType Directory -Force $estado | Out-Null
        Write-TextoSemBom (Join-Path $estado 'releases.json') $json
        $visto = [pscustomobject]@{ Releases = @(); Erro = ''; Paginas = @() }
        $env:AWIKA_GH_DE_MENTIRA = $estado
        try { $visto.Releases = @(Get-Releases $gh 'dono/repositorio') } catch { $visto.Erro = "$_" }
        finally { Remove-Item Env:\AWIKA_GH_DE_MENTIRA -ErrorAction SilentlyContinue }
        $pedidos = Join-Path $estado 'chamadas.log'
        if (Test-Path $pedidos) { $visto.Paginas = @(Get-Content $pedidos | ForEach-Object { $_ -replace '^api repos/dono/repositorio/releases\?', '' }) }
        return $visto
    }
    # Releases de outro produto, que o atualizador do desktop não enxerga.
    function De-OutroProduto([int]$quantos) {
        return @(1..$quantos | ForEach-Object { [pscustomobject]@{ tag_name = "server-v1.$_.0"; draft = $false; prerelease = $false; assets = @() } })
    }
    function Do-Desktop([string]$versao) { return [pscustomobject]@{ tag_name = "$prefixo$versao"; draft = $false; prerelease = $false; assets = @() } }
    function Em-Json($releases) { return ConvertTo-Json -InputObject @($releases) -Depth 4 }
    function Paginas-Pedidas([int]$quantas) { return @(1..$quantas | ForEach-Object { "per_page=$($paginacao.PorPagina)&page=$_" }) }
    function Esperar-Listagem([string]$nome, $visto, [int]$releases, [int]$paginas, $maior) {
        $motivos = @()
        if ($visto.Erro) { $motivos += "a listagem parou: $($visto.Erro)" }
        if ($visto.Releases.Count -ne $releases) { $motivos += "vieram $($visto.Releases.Count) releases, e nao $releases" }
        if (($visto.Paginas -join ' ') -cne ((Paginas-Pedidas $paginas) -join ' ')) { $motivos += "os pedidos foram: $($visto.Paginas -join ' ')" }
        $achada = Get-MaiorVersaoPublica $visto.Releases $prefixo
        if ("$achada" -ne "$maior") { $motivos += "a maior versao publica saiu '$achada', e nao '$maior'" }
        Anotar-Caso $nome $motivos
    }

    # A mesma lista que o teste do cliente do app lê (`tests/atualizacao.rs`): a primeira página
    # vem cheia e sem nada que sirva, e a versão está na segunda. O app e o script escolhem a mesma.
    $emDuasPaginas = Get-Content -Raw (Join-Path $script:PastaDoDesktop 'crates\cliente\tests\casos\releases-em-duas-paginas.json')
    $daLista = @($emDuasPaginas | ConvertFrom-Json | ForEach-Object { $_ })
    $motivos = @()
    if ($daLista.Count -le $paginacao.PorPagina) { $motivos += 'a lista de teste cabe numa pagina so' }
    if (Get-MaiorVersaoPublica @($daLista | Select-Object -First $paginacao.PorPagina) $prefixo) { $motivos += 'a primeira pagina da lista de teste ja traz uma versao publica' }
    Anotar-Caso 'releases: a lista de teste so tem versao publica depois da primeira pagina' $motivos
    Esperar-Listagem 'releases: a versao que so aparece na segunda pagina e achada, a mesma que o app escolhe' (Listar-Releases $emDuasPaginas) $daLista.Count 2 '0.2.0'

    # Cem releases de outro produto na frente: era o que a janela de uma página só deixava de fora.
    $cemNaFrente = @(De-OutroProduto 100) + (Do-Desktop '0.3.0')
    Esperar-Listagem 'releases: cem de outro produto na frente nao escondem o do desktop' (Listar-Releases (Em-Json $cemNaFrente)) 101 4 '0.3.0'
    Esperar-Listagem 'releases: repositorio sem release nenhum' (Listar-Releases '[]') 0 1 ''
    # Uma página cheia não diz que acabou: a seguinte é pedida, e vem vazia.
    Esperar-Listagem 'releases: uma pagina cheia pede a seguinte' (Listar-Releases (Em-Json (@(De-OutroProduto ($paginacao.PorPagina - 1)) + (Do-Desktop '0.4.0')))) $paginacao.PorPagina 2 '0.4.0'

    # No teto de páginas o script para: uma etapa do release não decide com a lista pela metade.
    $semFim = Listar-Releases (Em-Json (De-OutroProduto ($paginacao.PorPagina * $paginacao.Teto)))
    $motivos = @()
    if ($semFim.Erro.IndexOf('a lista de releases nao acabou', [StringComparison]::Ordinal) -lt 0) { $motivos += "nao parou no teto: '$($semFim.Erro)'" }
    if (($semFim.Paginas -join ' ') -cne ((Paginas-Pedidas $paginacao.Teto) -join ' ')) { $motivos += "foram $($semFim.Paginas.Count) pedidos, e nao $($paginacao.Teto), um por pagina" }
    Anotar-Caso 'releases: lista que nao acaba para no teto de paginas' $motivos

    # --- Se há um Windows Sandbox aberto ---
    # O `wsb` é o de mentira e os processos são uma lista de nomes: nada aqui abre, procura ou
    # fecha um Sandbox de verdade. As respostas e os nomes são os medidos com o aplicativo do
    # Windows Sandbox 0.8.114 (Get-SandboxAberto, em comum.ps1).
    $wsb = Join-Path $PSScriptRoot 'wsb-de-mentira.ps1'
    $idAberto = '5df1bd71-6dfd-4cd7-95c7-dbcb83522774'
    $outroId = 'fb09ce3d-e0d0-405b-a4a9-9967b3118801'
    function Lista-DoWsb([string[]]$ids) {
        return ConvertTo-Json -InputObject ([ordered]@{ WindowsSandboxEnvironments = @($ids | ForEach-Object { [ordered]@{ Id = $_ } }) }) -Depth 4
    }
    $listaVazia = Lista-DoWsb @()
    $listaComUm = Lista-DoWsb @($idAberto)
    # Um computador sem Sandbox, mas com o servidor do aplicativo vivo e outro programa com "sandbox" no nome.
    $semSandbox = @('explorer', 'svchost', 'codex-windows-sandbox-service', 'WindowsSandboxServer')
    $comSandbox = $semSandbox + @('WindowsSandboxRemoteSession', 'vmmemWindowsSandbox')
    $estadosDoWsb = 0
    # Roda a ação com o `wsb` de mentira respondendo `$lista` e saindo com `$codigo`, e devolve o
    # que ela devolveu, o erro que ela lançou, as chamadas que o `wsb` recebeu e as pastas de onde
    # cada uma partiu. A ação roda a partir da área do teste, que não é a pasta do Windows.
    function Com-Wsb([string]$lista, [int]$codigo, [scriptblock]$acao, [switch]$FalharAoParar) {
        $script:estadosDoWsb++
        $estado = Join-Path $area "wsb-$script:estadosDoWsb"
        New-Item -ItemType Directory -Force $estado | Out-Null
        Write-TextoSemBom (Join-Path $estado 'lista.txt') $lista
        Write-TextoSemBom (Join-Path $estado 'codigo.txt') "$codigo"
        if ($FalharAoParar) { New-Item -ItemType File (Join-Path $estado 'falhar-ao-parar') | Out-Null }
        $visto = [pscustomobject]@{ Resultado = $null; Erro = ''; Chamadas = @(); Pastas = @() }
        $env:AWIKA_WSB_DE_MENTIRA = $estado
        Push-Location $area
        try { $visto.Resultado = & $acao } catch { $visto.Erro = "$_" }
        finally { Pop-Location; Remove-Item Env:\AWIKA_WSB_DE_MENTIRA -ErrorAction SilentlyContinue }
        $chamadas = Join-Path $estado 'chamadas.log'
        if (Test-Path $chamadas) { $visto.Chamadas = @(Get-Content $chamadas) }
        $pastas = Join-Path $estado 'pastas.log'
        if (Test-Path $pastas) { $visto.Pastas = @(Get-Content $pastas) }
        return $visto
    }
    # O `wsb` sobe o processo de fundo do Sandbox quando ele não está vivo, e esse processo herda a
    # pasta de onde o `wsb` partiu e a segura até a conta sair: toda chamada parte da pasta do Windows.
    function Motivos-DaPasta($visto) {
        if ($visto.Pastas.Count -ne $visto.Chamadas.Count) { return @("o wsb anotou $($visto.Chamadas.Count) chamadas e $($visto.Pastas.Count) pastas") }
        $fora = @($visto.Pastas | Where-Object { $_.TrimEnd('\') -ne $env:SystemRoot.TrimEnd('\') } | Sort-Object -Unique)
        if ($fora.Count -gt 0) { return @("o wsb partiu de '$($fora -join "', '")', e nao da pasta do Windows") }
        return @()
    }
    # `$qualWsb` vazio é o computador sem `wsb`. Get-SandboxAberto e Test-SandboxAberto têm de
    # concordar, e o `wsb`, quando há, só recebe o pedido da lista, uma vez para cada uma.
    function Esperar-Sandbox([string]$nome, [string]$qualWsb, [string]$lista, [int]$codigo, [string[]]$processos, [bool]$aberto, [string]$trecho = '') {
        $visto = Com-Wsb $lista $codigo { [pscustomobject]@{ Texto = (Get-SandboxAberto $qualWsb $processos); Aberto = (Test-SandboxAberto $qualWsb $processos) } }
        $motivos = @()
        if ($visto.Erro) { $motivos += "parou: $($visto.Erro)" }
        else {
            $texto = [string]$visto.Resultado.Texto
            if ([bool]$texto -ne $aberto) { $motivos += $(if ($aberto) { 'nao viu o Sandbox aberto' } else { "viu um Sandbox aberto: $texto" }) }
            if ($visto.Resultado.Aberto -ne [bool]$texto) { $motivos += "Test-SandboxAberto saiu $($visto.Resultado.Aberto), e Get-SandboxAberto, '$texto'" }
            if ($trecho -and $texto.IndexOf($trecho, [StringComparison]::Ordinal) -lt 0) { $motivos += "o que foi visto nao traz '$trecho': '$texto'" }
        }
        $esperadas = if ($qualWsb) { 'list --raw | list --raw' } else { '' }
        if (($visto.Chamadas -join ' | ') -cne $esperadas) { $motivos += "o wsb recebeu: '$($visto.Chamadas -join ' | ')'" }
        $motivos += @(Motivos-DaPasta $visto)
        Anotar-Caso $nome $motivos
    }

    Esperar-Sandbox 'sandbox: computador sem Sandbox nem servidor' $wsb $listaVazia 0 @('explorer', 'svchost') $false
    Esperar-Sandbox 'sandbox: o servidor ocioso do aplicativo nao e um Sandbox aberto' $wsb $listaVazia 0 $semSandbox $false
    Esperar-Sandbox 'sandbox: aberto, com o wsb e os processos' $wsb $listaComUm 0 $comSandbox $true 'o wsb lista 1 em execucao; processo vmmemWindowsSandbox, WindowsSandboxRemoteSession'
    Esperar-Sandbox 'sandbox: o wsb lista, sem janela' $wsb $listaComUm 0 $semSandbox $true 'o wsb lista 1 em execucao'
    Esperar-Sandbox 'sandbox: abrindo, a janela antes de o wsb listar' $wsb $listaVazia 0 ($semSandbox + 'WindowsSandboxRemoteSession') $true 'processo WindowsSandboxRemoteSession'
    Esperar-Sandbox 'sandbox: so a maquina do Sandbox' $wsb $listaVazia 0 ($semSandbox + 'vmmemWindowsSandbox') $true 'processo vmmemWindowsSandbox'
    Esperar-Sandbox 'sandbox: dois listados' $wsb (Lista-DoWsb @($idAberto, $outroId)) 0 $comSandbox $true 'o wsb lista 2 em execucao'
    Esperar-Sandbox 'sandbox: ambiente com id fora do formato ainda conta' $wsb (Lista-DoWsb @('nao-e-um-id')) 0 $semSandbox $true 'o wsb lista 1 em execucao'
    Esperar-Sandbox 'sandbox: sem wsb, o servidor ocioso' '' '' 0 $semSandbox $false
    Esperar-Sandbox 'sandbox: sem wsb, a janela do Sandbox que vinha com o Windows' '' '' 0 ($semSandbox + 'WindowsSandboxClient') $true 'processo WindowsSandboxClient'
    Esperar-Sandbox 'sandbox: sem wsb, o Sandbox que vinha com o Windows' '' '' 0 ($semSandbox + 'WindowsSandbox') $true 'processo WindowsSandbox'
    Esperar-Sandbox 'sandbox: wsb que falha, com o servidor ocioso' $wsb 'o servico do Windows Sandbox nao respondeu' 1 $semSandbox $false
    Esperar-Sandbox 'sandbox: wsb que falha nao esconde a janela' $wsb 'o servico do Windows Sandbox nao respondeu' 1 $comSandbox $true 'processo vmmemWindowsSandbox, WindowsSandboxRemoteSession'
    Esperar-Sandbox 'sandbox: resposta do wsb que nao e JSON' $wsb $idAberto 0 $semSandbox $false
    Esperar-Sandbox 'sandbox: resposta do wsb sem a lista de ambientes' $wsb '{ "Outro": [] }' 0 $semSandbox $false

    # Fechar: o `wsb stop` para cada ambiente listado com id no formato, e depois as janelas.
    $janelasEncerradas = 0
    function Esperar-Fechamento([string]$nome, [string]$qualWsb, [string]$lista, [string[]]$esperadas, [switch]$FalharAoParar) {
        $script:janelasEncerradas = 0
        $visto = Com-Wsb $lista 0 { Stop-SandboxesAbertos $qualWsb { $script:janelasEncerradas++ } } -FalharAoParar:$FalharAoParar
        $motivos = @()
        if ($visto.Erro) { $motivos += "parou: $($visto.Erro)" }
        if (($visto.Chamadas -join ' | ') -cne ($esperadas -join ' | ')) { $motivos += "o wsb recebeu: '$($visto.Chamadas -join ' | ')'" }
        if ($script:janelasEncerradas -ne 1) { $motivos += "as janelas foram encerradas $script:janelasEncerradas vezes, e nao uma" }
        $motivos += @(Motivos-DaPasta $visto)
        Anotar-Caso $nome $motivos
    }
    Esperar-Fechamento 'fechar: para pelo wsb cada ambiente, menos o de id fora do formato, e encerra as janelas' $wsb (Lista-DoWsb @($idAberto, 'nao-e-um-id', $outroId)) @('list --raw', "stop --id $idAberto", "stop --id $outroId")
    Esperar-Fechamento 'fechar: nada listado, so as janelas' $wsb $listaVazia @('list --raw')
    Esperar-Fechamento 'fechar: sem wsb, so as janelas' '' '' @()
    Esperar-Fechamento 'fechar: wsb que nao para nao impede de encerrar as janelas' $wsb $listaComUm @('list --raw', "stop --id $idAberto") -FalharAoParar

    # Abrir: a janela do Sandbox parte da pasta do Windows, qualquer que seja a pasta do script. Um
    # programa de mentira anota a pasta de onde partiu no arquivo que receberia como configuração.
    $ondeEstou = Join-Path $area 'onde-estou.cmd'
    Set-Content -LiteralPath $ondeEstou -Value '@cd>"%~1"' -Encoding Ascii
    $anotada = Join-Path $area 'pasta-da-janela.txt'
    $motivos = @()
    Push-Location $area
    try {
        $processo = Start-WindowsSandbox $anotada $ondeEstou
        if (-not $processo) { $motivos += 'nao devolveu o processo' }
        elseif (-not $processo.WaitForExit(30000)) { $motivos += 'o programa de mentira nao terminou' }
    } catch { $motivos += "parou: $_" } finally { Pop-Location }
    if ($motivos.Count -eq 0) {
        $pasta = if (Test-Path $anotada) { (Get-Content -Raw -LiteralPath $anotada).Trim() } else { '' }
        if ($pasta.TrimEnd('\') -ne $env:SystemRoot.TrimEnd('\')) { $motivos += "a janela partiu de '$pasta', e nao da pasta do Windows" }
    }
    Anotar-Caso 'abrir: a janela do Sandbox parte da pasta do Windows' $motivos

    # Os dois scripts que abrem o Sandbox perguntam pela regra de comum.ps1, e não procuram processo
    # por conta própria; e o abrem por ela, que fixa a pasta de onde a janela parte.
    foreach ($nome in 'qa-sandbox.ps1', 'ver-atualizacao.ps1') {
        $texto = Get-Content -Raw (Join-Path $PSScriptRoot "..\$nome")
        $motivos = @()
        if ($texto -match 'Get-Process') { $motivos += 'procura processo por conta propria' }
        foreach ($funcao in 'Get-SandboxAberto', 'Stop-SandboxesAbertos', 'Start-WindowsSandbox') { if ($texto -notmatch $funcao) { $motivos += "nao usa $funcao" } }
        if ($texto -match 'Start-Process[^\r\n]*WindowsSandbox') { $motivos += 'abre o Sandbox por conta propria' }
        Anotar-Caso "sandbox: o $nome usa a regra de comum.ps1" $motivos
    }

    # --- A guarda dos roteiros que rodam dentro do Sandbox ---
    # Os roteiros de verdade são só lidos e analisados. O que roda aqui é a primeira instrução de
    # cada um, sozinha, e só depois de o analisador dizer que ela é um `if` com um `throw`.
    $recusa = 'so roda dentro do Windows Sandbox'
    # Roda só a guarda, num processo à parte que se vê como a conta dada. 0: seguiu. 3: parou.
    function Rodar-SoAGuarda([string]$guarda, [string]$conta) {
        $comando = "try { $guarda; exit 0 } catch { [Console]::Out.Write(`"`$_`"); exit 3 }"
        $inicio = New-Object Diagnostics.ProcessStartInfo
        $inicio.FileName = 'powershell.exe'
        $inicio.Arguments = '-NoProfile -NonInteractive -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($comando))
        $inicio.UseShellExecute = $false
        $inicio.CreateNoWindow = $true
        $inicio.RedirectStandardOutput = $true
        $inicio.EnvironmentVariables['USERNAME'] = $conta
        $processo = [Diagnostics.Process]::Start($inicio)
        $dito = $processo.StandardOutput.ReadToEnd()
        $processo.WaitForExit()
        return [pscustomobject]@{ codigo = $processo.ExitCode; dito = $dito }
    }
    foreach ($nome in 'qa-sandbox-dentro.ps1', 'ver-atualizacao-dentro.ps1') {
        $roteiro = Join-Path $PSScriptRoot "..\$nome"
        $problemas = @(Get-ProblemasDaGuardaDoSandbox $roteiro)
        Anotar-Caso "guarda: o $nome comeca por ela" $problemas
        if ($problemas.Count -gt 0) { continue }
        $guarda = Get-TextoDaGuardaDoSandbox $roteiro

        $fora = Rodar-SoAGuarda $guarda 'pessoa'
        $motivos = @()
        if ($fora.codigo -ne 3) { $motivos += "fora do Sandbox a guarda saiu com o codigo $($fora.codigo), e nao parou" }
        if ($fora.dito.IndexOf($recusa, [StringComparison]::Ordinal) -lt 0) { $motivos += "a recusa nao diz por que: '$($fora.dito)'" }
        Anotar-Caso "guarda: fora do Sandbox, o $nome para" $motivos

        $dentro = Rodar-SoAGuarda $guarda $script:ContaDoSandbox
        $motivos = @()
        if ($dentro.codigo -ne 0) { $motivos += "na conta do Sandbox a guarda saiu com o codigo $($dentro.codigo): '$($dentro.dito)'" }
        Anotar-Caso "guarda: na conta do Sandbox, o $nome segue" $motivos
    }

    # O analisador, contra roteiros de mentira: o certo passa, e cada defeito é apontado. São
    # arquivos de uma linha ou duas, numa pasta temporária, que ninguém executa.
    $certa = "if (`$env:USERNAME -ne 'WDAGUtilityAccount') { throw 'fora do Sandbox' }"
    function Roteiro-DeMentira([string]$texto) {
        $arquivo = Join-Path $area ("roteiro-" + [guid]::NewGuid().ToString('N') + '.ps1')
        Write-TextoSemBom $arquivo $texto
        return $arquivo
    }
    function Esperar-Problema([string]$caso, [string]$trecho, [string]$texto) {
        $problemas = @(Get-ProblemasDaGuardaDoSandbox (Roteiro-DeMentira $texto))
        $motivos = @()
        if ($problemas.Count -eq 0) { $motivos += 'nenhum problema apontado' }
        elseif (($problemas -join ' | ').IndexOf($trecho, [StringComparison]::Ordinal) -lt 0) { $motivos += "apontou outra coisa: $($problemas -join ' | ')" }
        Anotar-Caso $caso $motivos
    }
    Anotar-Caso 'analisador: roteiro que comeca pela guarda passa' @(Get-ProblemasDaGuardaDoSandbox (Roteiro-DeMentira "param([switch]`$X, [int]`$N = 3)`n# comentario`n$certa`n'segue'"))
    Esperar-Problema 'analisador: roteiro sem guarda' 'a primeira instrucao do roteiro nao e a guarda' "param([switch]`$X)`n`$ErrorActionPreference = 'Stop'`n'segue'"
    Esperar-Problema 'analisador: guarda depois de outra instrucao' 'a primeira instrucao do roteiro nao e a guarda' "`$ErrorActionPreference = 'Stop'`n$certa"
    Esperar-Problema 'analisador: roteiro vazio' 'o roteiro nao tem instrucao nenhuma' "# so um comentario`n"
    Esperar-Problema 'analisador: guarda com senao' 'a guarda tem mais de um ramo' "if (`$env:USERNAME -ne 'WDAGUtilityAccount') { throw 'fora do Sandbox' } else { 'segue' }"
    Esperar-Problema 'analisador: guarda que so avisa' 'a guarda nao para o roteiro com um throw' "if (`$env:USERNAME -ne 'WDAGUtilityAccount') { Write-Warning 'fora do Sandbox' }"
    Esperar-Problema 'analisador: guarda com mais que o throw' 'a guarda nao para o roteiro com um throw' "if (`$env:USERNAME -ne 'WDAGUtilityAccount') { 'antes'; throw 'fora do Sandbox' }"
    Esperar-Problema 'analisador: guarda com outra conta' 'a guarda nao compara a conta com a do Sandbox' "if (`$env:USERNAME -ne 'Administrador') { throw 'fora do Sandbox' }"
    Esperar-Problema 'analisador: guarda com a comparacao invertida' 'a guarda nao compara a conta com a do Sandbox' "if (`$env:USERNAME -eq 'WDAGUtilityAccount') { throw 'fora do Sandbox' }"
    Esperar-Problema 'analisador: mensagem que roda codigo' 'a mensagem da guarda nao e um texto fixo' "if (`$env:USERNAME -ne 'WDAGUtilityAccount') { throw `"fora: `$(Get-Date)`" }"
    Esperar-Problema 'analisador: parametro cujo valor padrao roda codigo' 'o valor padrao de um parametro roda codigo antes da guarda' "param(`$Quando = (Get-Date))`n$certa"
    Esperar-Problema 'analisador: bloco que roda antes' 'ha um bloco que rodaria antes da guarda' "begin { 'antes' }`nend { $certa }"
    Esperar-Problema 'analisador: roteiro que nao se deixa analisar' 'o roteiro nao se deixa analisar' "if (`$env:USERNAME -ne 'WDAGUtilityAccount') { throw 'fora do Sandbox'"
} finally {
    Remove-AreaDeTeste $area
}

if ($falhas.Count -gt 0) { throw "teste da conferencia da atualizacao: $($falhas.Count) de $casos casos falharam: $($falhas -join '; ')" }
"teste da conferencia da atualizacao: $casos de $casos casos passaram"
