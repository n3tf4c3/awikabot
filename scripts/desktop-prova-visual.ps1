# Prova visual do app de desktop no Windows: abre o app de verdade contra um servidor local com o
# motor simulado e percorre o que só a tela mostra, gravando capturas da janela dele em cada passo:
# parear, criar um bot pelo formulário, aprovar e negar um pedido no cartão, parar uma resposta,
# receber o aviso do sistema com a janela minimizada, levar o teclado aos botões do cartão com Tab,
# carregar as mensagens anteriores de uma conversa longa, ver o botão de descer avisar de mensagem
# nova sem puxar a leitura para o fim, percorrer o quadro de tarefas (criar um ambiente e uma tarefa
# pelos formulários, ver as tarefas mudarem de coluna, abrir uma tarefa pela conversa do bot e
# aprovar o pedido dela pelo teclado, arquivar, ver as arquivadas (e a paginação com "Carregar mais")
# e os templates, criar um template que pede a revisão do juiz e outro com revisão por bot, criar uma
# rotina, ligá-la, rodá-la agora e ver o histórico dela, receber o aviso do sistema da tarefa que parou em Revisão, abri-la
# pela lista "Precisa de você", aprovar a entrega dela e ler a conta de
# uma tarefa, com o que o motor informou e com o que ele não informou), abrir "Integrações Google"
# (ver a prévia de escopos OAuth PKCE, preparar e cancelar o fluxo, salvar permissões por bot e ver
# o selo no cabeçalho da conversa), fechar e reabrir
# com a sessão que estava no cofre do sistema, no tema claro, rever "Motores" e "Integrações Google",
# recolher e abrir a barra dos bots,
# rever o quadro no tema claro, e desparear com o servidor fora do ar, que deixa um aviso na tela de
# pareamento até o "Tentar de novo" depois de o servidor voltar.
#
#   pnpm server:build
#   pnpm desktop:build
#   powershell -ExecutionPolicy Bypass -File scripts/desktop-prova-visual.ps1
#
# As teclas e os cliques vão por mensagem direto para a janela do app, nunca para a janela que
# estiver em foco, e a captura é só da janela dele. Os cliques são por coordenada, contadas para a
# janela no tamanho em que o app abre: mudou o desenho da tela, confira as coordenadas. As imagens
# ficam numa pasta temporária, cujo caminho o script imprime; a pasta de dados do servidor de teste
# é apagada no fim.
#
# O que a prova deixa no sistema e apaga no fim, se foi ela que criou: o item da sessão no
# Gerenciador de Credenciais (um item próprio desta execução, para não tocar na sessão de quem
# desenvolve), os avisos do app na central de notificações e o registro da identidade do build de
# desenvolvimento, que a GPUI grava ao mostrar o primeiro aviso. Durante a prova aparece um aviso
# de verdade na tela: é o que está sendo conferido.
param(
    [int]$Porta = 8893
)
$ErrorActionPreference = 'Stop'
$raiz = Split-Path -Parent $PSScriptRoot
$pacote = Join-Path $raiz 'apps\server\dist\server.mjs'
$exe = Join-Path $raiz 'apps\desktop\target\debug\awikabot.exe'
foreach ($arquivo in @($pacote, $exe)) {
    if (-not (Test-Path $arquivo)) { throw "falta $arquivo; rode os dois builds do cabecalho deste script" }
}
$saida = Join-Path ([IO.Path]::GetTempPath()) ("awikabot-prova-visual-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
$dados = Join-Path $saida 'dados-do-servidor'
New-Item -ItemType Directory -Force $dados | Out-Null

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class JanelaDoApp {
    public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lParam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hwnd, StringBuilder sb, int max);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hwnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hwnd, IntPtr depois, int x, int y, int largura, int altura, uint flags);
    [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr hwnd, int comando);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool PostMessageW(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref POINT ponto);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    // A janela principal do app pelo título: em sessão elevada o MainWindowHandle do .NET pode
    // apontar para a sobreposição UAC_InputIndicatorOverlayWnd (50x50, sem título) em vez da janela.
    public static IntPtr JanelaPrincipal(uint alvo, string titulo) {
        IntPtr achada = IntPtr.Zero;
        EnumWindows((hwnd, _) => {
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pid != alvo || !IsWindowVisible(hwnd)) return true;
            var sb = new StringBuilder(128);
            GetWindowTextW(hwnd, sb, sb.Capacity);
            if (sb.ToString() == titulo) {
                achada = hwnd;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return achada;
    }
}
'@

$env:NODE_ENV = 'test'; $env:AWIKA_HOST = '127.0.0.1'; $env:AWIKA_PORTA = "$Porta"; $env:AWIKA_PORTA_GANCHO = "$($Porta + 1)"
$env:AWIKA_DADOS = $dados; $env:AWIKA_MOTOR = 'simulado'
$env:AWIKA_GOOGLE_CLIENT_ID = 'cliente-google-prova-visual'
$prova = "visual-" + (Get-Date -Format 'yyyyMMddHHmmss')
$env:AWIKA_COFRE_DE_PROVA = $prova
$itemNoCofre = "sessao.awikabot (prova $prova)"
# A identidade do build de desenvolvimento, como está em apps/desktop/crates/app/src/janela.rs.
$identidade = 'awikabot.desktop.desenvolvimento'
$registroDaIdentidade = "HKCU:\Software\Classes\AppUserModelId\$identidade"
$registroJaExistia = Test-Path $registroDaIdentidade
$base = "http://127.0.0.1:$Porta"
$script:servidor = $null
$script:app = $null
$script:janela = [IntPtr]::Zero

function AbrirApp([string]$tema) {
    $env:AWIKA_TEMA = $tema
    $script:app = Start-Process -FilePath $exe -PassThru
    $script:janela = [IntPtr]::Zero
    # A primeira abertura depois de um build pode levar perto de dez segundos.
    for ($i = 0; $i -lt 120 -and $script:janela -eq [IntPtr]::Zero; $i++) {
        Start-Sleep -Milliseconds 250
        $script:janela = [JanelaDoApp]::JanelaPrincipal([uint32]$script:app.Id, 'awikabot')
    }
    if ($script:janela -eq [IntPtr]::Zero) { throw 'a janela do app nao apareceu' }
    Start-Sleep -Milliseconds 1500
}
function FecharApp {
    if ($script:app -and -not $script:app.HasExited) { Stop-Process -Id $script:app.Id -Force -Confirm:$false }
    Start-Sleep -Milliseconds 700
}
function NoCofre { [bool](cmdkey /list | Select-String -SimpleMatch $itemNoCofre) }
# Apaga do cofre o item desta execução, se ele ainda está lá. O nome tem espaço: o cmdkey só o aceita
# com as aspas depois do "/delete:", e o PowerShell, ao passar o argumento, as poria antes. Por isso
# a linha de comando vai pronta ao cmd.
function ApagarDoCofre {
    if (-not (NoCofre)) { return }
    cmd /c "cmdkey /delete:`"$itemNoCofre`"" | Out-Null
    if (NoCofre) { Write-Warning "o item da prova ficou no cofre do sistema: $itemNoCofre" }
}
function Digitar([string]$texto, [int]$pausaMs = 15) {
    foreach ($letra in $texto.ToCharArray()) {
        [JanelaDoApp]::PostMessageW($script:janela, 0x0102, [IntPtr][int]$letra, [IntPtr]1) | Out-Null
        if ($pausaMs -gt 0) { Start-Sleep -Milliseconds $pausaMs }
    }
    Start-Sleep -Milliseconds 300
}
function Tecla([int]$codigoDaTecla) {
    [JanelaDoApp]::PostMessageW($script:janela, 0x0100, [IntPtr]$codigoDaTecla, [IntPtr]1) | Out-Null
    [JanelaDoApp]::PostMessageW($script:janela, 0x0101, [IntPtr]$codigoDaTecla, [IntPtr]0xC0000001) | Out-Null
    Start-Sleep -Milliseconds 120
}
function Clicar([int]$x, [int]$y) {
    $onde = [IntPtr](($y -shl 16) -bor $x)
    [JanelaDoApp]::PostMessageW($script:janela, 0x0200, [IntPtr]0, $onde) | Out-Null
    [JanelaDoApp]::PostMessageW($script:janela, 0x0201, [IntPtr]1, $onde) | Out-Null
    [JanelaDoApp]::PostMessageW($script:janela, 0x0202, [IntPtr]0, $onde) | Out-Null
    Start-Sleep -Milliseconds 400
}
# A roda do mouse sobre um ponto da janela: entalhes positivos sobem, negativos descem. A mensagem
# leva o ponto na tela, não na janela.
function Rolar([int]$x, [int]$y, [int]$entalhes) {
    $ponto = New-Object JanelaDoApp+POINT
    $ponto.X = $x; $ponto.Y = $y
    [JanelaDoApp]::ClientToScreen($script:janela, [ref]$ponto) | Out-Null
    $onde = [IntPtr](($ponto.Y -shl 16) -bor ($ponto.X -band 0xFFFF))
    $passo = if ($entalhes -ge 0) { 120 } else { -120 }
    $roda = [IntPtr][int](($passo -band 0xFFFF) -shl 16)
    for ($i = 0; $i -lt [Math]::Abs($entalhes); $i++) {
        [JanelaDoApp]::PostMessageW($script:janela, 0x020A, $roda, $onde) | Out-Null
        Start-Sleep -Milliseconds 30
    }
    Start-Sleep -Milliseconds 400
}
function RedimensionarJanelaDaProva([int]$largura, [int]$altura) {
    $fora = New-Object JanelaDoApp+RECT
    $dentro = New-Object JanelaDoApp+RECT
    if (-not [JanelaDoApp]::GetWindowRect($script:janela, [ref]$fora) -or
        -not [JanelaDoApp]::GetClientRect($script:janela, [ref]$dentro)) { throw 'falha ao medir a janela' }
    $larguraExterna = $largura + ($fora.Right - $fora.Left) - $dentro.Right
    $alturaExterna = $altura + ($fora.Bottom - $fora.Top) - $dentro.Bottom
    # SWP_NOMOVE, SWP_NOZORDER e SWP_NOACTIVATE mantêm a posição e o foco.
    if (-not [JanelaDoApp]::SetWindowPos($script:janela, [IntPtr]::Zero, 0, 0, $larguraExterna, $alturaExterna, 0x16)) {
        throw 'falha ao redimensionar a janela'
    }
    Start-Sleep -Milliseconds 700
    if (-not [JanelaDoApp]::GetClientRect($script:janela, [ref]$dentro) -or
        $dentro.Right -ne $largura -or $dentro.Bottom -ne $altura) { throw "a janela nao chegou a ${largura}x${altura}" }
}
function Capturar([string]$nome) {
    $r = New-Object JanelaDoApp+RECT
    [JanelaDoApp]::GetClientRect($script:janela, [ref]$r) | Out-Null
    $imagem = New-Object System.Drawing.Bitmap ($r.Right - $r.Left), ($r.Bottom - $r.Top)
    $desenho = [System.Drawing.Graphics]::FromImage($imagem)
    $hdc = $desenho.GetHdc(); [JanelaDoApp]::PrintWindow($script:janela, $hdc, 3) | Out-Null; $desenho.ReleaseHdc($hdc); $desenho.Dispose()
    $imagem.Save((Join-Path $saida $nome), [System.Drawing.Imaging.ImageFormat]::Png); $imagem.Dispose()
}
# Os avisos do app que estão na central de notificações do Windows: o titulo e o texto de cada um.
function AvisosDoSistema {
    try {
        $null = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
        @([Windows.UI.Notifications.ToastNotificationManager]::History.GetHistory($identidade) | ForEach-Object {
            ($_.Content.GetElementsByTagName('text') | ForEach-Object { $_.InnerText }) -join ' | '
        })
    } catch { @("nao foi possivel ler os avisos do sistema: $($_.Exception.Message)") }
}
function LimparAvisosDoSistema {
    try {
        $null = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
        [Windows.UI.Notifications.ToastNotificationManager]::History.Clear($identidade)
    } catch { }
}
# Um pedido ao servidor como outro aparelho faria. O corpo vai em UTF-8.
function Pedir([string]$metodo, [string]$caminho, $corpo, [string]$token) {
    $cabecalhos = @{ accept = 'application/json' }
    if ($token) { $cabecalhos.authorization = "Bearer $token" }
    $opcoes = @{ Method = $metodo; Uri = "$base$caminho"; Headers = $cabecalhos; TimeoutSec = 10 }
    if ($null -ne $corpo) {
        $opcoes.Body = [Text.Encoding]::UTF8.GetBytes(($corpo | ConvertTo-Json -Compress))
        $opcoes.ContentType = 'application/json'
    }
    Invoke-RestMethod @opcoes
}
function CodigoDePareamento {
    ((& node $pacote parear) -join ' ') -replace '.*?([A-Z2-7]{4}-[A-Z2-7]{4}-[A-Z2-7]{4}).*', '$1'
}
# Sobe o servidor de teste, sempre com a mesma pasta de dados, e espera ele responder.
function SubirServidor {
    $script:servidor = Start-Process -FilePath 'node' -ArgumentList "`"$pacote`"" -PassThru -WindowStyle Hidden
    $no_ar = $false
    for ($i = 0; $i -lt 40 -and -not $no_ar; $i++) {
        Start-Sleep -Milliseconds 250
        try { $no_ar = (Invoke-WebRequest -UseBasicParsing "$base/healthz" -TimeoutSec 2).StatusCode -eq 200 } catch { }
    }
    if (-not $no_ar) { throw "o servidor de teste nao subiu na porta $Porta" }
}
function PararServidor {
    if ($script:servidor -and -not $script:servidor.HasExited) {
        Stop-Process -Id $script:servidor.Id -Force -Confirm:$false
        $script:servidor.WaitForExit(5000) | Out-Null
    }
}
function AparelhosAtivos { @((& node $pacote dispositivos) -match '  ativo  ').Count }
# Espera o bot terminar a resposta, como outro aparelho veria pela lista de bots.
function EsperarTurno([string]$botId, [string]$token) {
    for ($i = 0; $i -lt 40; $i++) {
        $bot = @((Pedir 'GET' '/v1/bots' $null $token).bots | Where-Object { $_.id -eq $botId })[0]
        if ($bot -and -not $bot.turnoAtivo) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "o bot $botId nao terminou a resposta"
}
# O servidor responde JSON sem charset, e o Windows PowerShell 5.1 lê isso como Latin-1: o que vem do
# servidor com acento chega trocado. As conferências abaixo comparam só o que é ASCII.
# Cria uma tarefa num ambiente, como outro aparelho faria; ela nasce no Backlog.
function NovaTarefa([string]$ambienteId, [string]$botId, [string]$titulo, [string]$token) {
    Pedir 'POST' "/v1/ambientes/$ambienteId/tarefas" @{ botId = $botId; titulo = $titulo } $token
}
function MoverTarefa([string]$tarefaId, [string]$para, [string]$token) {
    Pedir 'POST' "/v1/tarefas/$tarefaId/mover" @{ para = $para } $token | Out-Null
}
# Espera a tarefa chegar a uma coluna, como outro aparelho a veria: só o servidor diz que chegou.
function EsperarColuna([string]$tarefaId, [string]$coluna, [string]$token) {
    for ($i = 0; $i -lt 80; $i++) {
        if ((Pedir 'GET' "/v1/tarefas/$tarefaId" $null $token).coluna -eq $coluna) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "a tarefa $tarefaId nao chegou a coluna $coluna"
}
# Espera a tarefa chegar a uma coluna com um desfecho: na Revisão, é o desfecho que diz quem ela espera.
function EsperarDesfecho([string]$tarefaId, [string]$coluna, [string]$desfecho, [string]$token) {
    for ($i = 0; $i -lt 120; $i++) {
        $tarefa = Pedir 'GET' "/v1/tarefas/$tarefaId" $null $token
        if ($tarefa.coluna -eq $coluna -and $tarefa.desfecho -eq $desfecho) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "a tarefa $tarefaId nao chegou a coluna $coluna com o desfecho $desfecho"
}
# Os pedidos de aprovação pendentes de uma tarefa, e a espera por uma quantidade deles.
function PedidosPendentesDaTarefa([string]$tarefaId, [string]$token) {
    @((Pedir 'GET' '/v1/aprovacoes' $null $token).aprovacoes | Where-Object { $_.tarefaId -eq $tarefaId })
}
function EsperarPedidosDaTarefa([string]$tarefaId, [string]$token, [int]$quantos) {
    for ($i = 0; $i -lt 80; $i++) {
        if (@(PedidosPendentesDaTarefa $tarefaId $token).Count -eq $quantos) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "a tarefa $tarefaId nao ficou com $quantos pedido(s) pendente(s)"
}
# Uma conferência que para a prova: o que a captura mostra tem de bater com o que o servidor diz.
function Exigir([bool]$condicao, [string]$oQue) {
    if (-not $condicao) { throw "a prova esperava: $oQue" }
}

# Onde ficam os botões, na janela do tamanho em que o app abre (980 por 680).
$novoBot = @(190, 27)        # no alto da lateral
$aprovar = @(315, 336)       # no cartão de aprovação de uma conversa nova: uma mensagem de uma linha, a resposta e o cartão
$negar = @(392, 336)
$primeiroBot = @(120, 85)    # a primeira linha da lista de bots
$segundoBot = @(120, 135)    # a segunda linha da lista de bots
$terceiroBot = @(120, 185)   # a terceira
$meioDaConversa = @(610, 350)
$carregarAnteriores = @(610, 116) # no alto da conversa, rolada até o começo
$descer = @(884, 587)        # no canto de baixo da conversa, acima do campo de mensagem
$parar = @(925, 643)         # à direita do campo de mensagem, no lugar do "Enviar"
$desparear = @(119, 653)     # no pé da lateral
$motores = @(119, 615)       # acima do "Desparear"
$recolherBarra = @(212, 577) # à direita do estado da conexão, acima do "Motores"
$abrirBarra = @(28, 615)     # na barra recolhida, acima do ícone de desparear
$tentarDesparear = @(356, 286) # abaixo do aviso do despareamento sem servidor; medido no Windows em 20/12 (botão em y=271..300)
# O quadro de tarefas. Com um ambiente só, ele é a única linha da seção "Ambientes", entre a lista
# de bots e o rodapé da lateral.
$novoAmbiente = @(169, 498)      # o botão da seção; com um ambiente na lista ele sobe quatro pontos, e o clique ainda o pega
$primeiroAmbiente = @(60, 530)   # a linha do ambiente
$cabecalhoTemplates = @(632, 27) # os botões do cabeçalho do quadro
$cabecalhoArquivadas = @(728, 27)
$novaTarefa = @(920, 27)
$tarefaBotArquivo = @(380, 380)       # no formulário de tarefa: a terceira opção da lista de bots,
$tarefaTemplateRevisor = @(519, 466)  # o terceiro template,
$tarefaPrioridadeAlta = @(421, 552)   # a prioridade "Alta"
$salvarTarefa = @(286, 616)
$pararDoCartao = @(610, 185)     # o botão do primeiro cartão da coluna Rodando, com o selo de espera
$cartaoRodando = @(610, 125)     # o título do mesmo cartão
$quartoBot = @(120, 235)          # a quarta linha da lista de bots
$abrirTarefaDoBot = @(893, 129)   # na conversa de um bot sem mensagens, que roda uma tarefa: a linha da tarefa fica no alto
$voltarAoQuadro = @(286, 82)     # na tarefa aberta
$arquivarDoCartao = @(899, 182)  # o botão do primeiro cartão da coluna Concluída
$primeiraArquivada = @(500, 127) # a primeira linha da lista de arquivadas
$cabecalhoRotinas = @(547, 27)   # à esquerda do "Templates", no cabeçalho do quadro
$novaRotina = @(841, 82)         # na tela de rotinas
$primeiraRotina = @(304, 152)    # o título da primeira linha da lista de rotinas
$ligarPrimeiraRotina = @(919, 161) # e o "Ligar" dela, no fim da linha
$rodarRotina = @(767, 112)       # no formulário da rotina que existe, ao lado do estado dela; medido no Windows em 09/12
$novoTemplate = @(831, 82)       # na tela de templates
$fecharTemplates = @(932, 82)
$templatePeloJuiz = @(396, 401)  # no formulário de template: a segunda opção da lista "Revisão",
$templatePeloBot = @(478, 401)   # a terceira ("Pelo bot"),
$nomeDoTemplate = @(350, 134)    # o campo "Nome", onde Enter salva mesmo com o formulário rolado,
$salvarTemplate = @(286, 500)    # e o "Salvar", abaixo da frase que explica a revisão
$aprovarEntrega = @(300, 238)    # na tarefa aberta que espera a pessoa, o primeiro botão, abaixo da conta e do comentário
$cartaoFalhou = @(758, 125)      # o título do primeiro cartão da coluna Falhou, a quarta de cinco
# A lista "Precisa de você": a entrada fica logo acima da seção "Ambientes", e as linhas, de 66
# pontos com 8 entre elas, começam abaixo do cabeçalho e da frase que explica a lista.
$precisaDeVoce = @(120, 452)
$primeiraPendencia = @(576, 148)
$entrePendencias = 74
# A tela "Integrações Google", medida no Windows em 15/12, na janela de 980 por 680.
$googleCabecalho = @(743, 42)          # o botão "Google" no cabeçalho da conversa
$motoresGoogle = @(741, 27)            # o botão "Integrações Google" no cabeçalho de "Motores"
$googleOAuthGmailEscrita = @(831, 410) # no cartão OAuth, com a tela no topo: Gmail → Escrita
$googleOAuthAgendaLeitura = @(759, 448) # Google Agenda → Leitura
$googlePrepararOAuth = @(365, 246)     # "Preparar autorização Google", com a tela rolada até o fim
$googleCancelarOAuth = @(447, 238)     # "Cancelar" do bloco "Concluir autorização", rolado até o fim
$googleBotGmailEscrita = @(831, 403)   # em "Permissões por bot", rolado até o fim: Gmail → Escrita
$googleBotAgendaLeitura = @(759, 441)  # Google Agenda → Leitura
$googleSalvarPermissoes = @(355, 636)  # "Salvar permissões do bot", rolado até o fim

try {
    SubirServidor

    # --- Parear -------------------------------------------------------------------
    AbrirApp 'escuro'
    Capturar '01-pareamento.png'
    Digitar $base
    Tecla 0x09                 # Tab
    Digitar (CodigoDePareamento)
    Capturar '02-preenchido.png'
    Tecla 0x0D                 # Enter
    Start-Sleep -Milliseconds 2500
    Capturar '03-pareado.png'

    # --- Bot criado pelo formulário --------------------------------------------------
    Clicar $novoBot[0] $novoBot[1]
    Start-Sleep -Milliseconds 800
    Digitar 'Scout'
    Tecla 0x09
    Tecla 0x09                 # nas instruções, Enter quebra a linha
    # Os acentos vão por código, para não depender de como o PowerShell lê este arquivo.
    $cedilha = [char]0xE7; $til = [char]0xE3; $agudo = [char]0xE1; $e_agudo = [char]0xE9; $o_til = [char]0xF5
    Digitar "Responda curto, em portugu$([char]0xEA)s."
    Tecla 0x0D
    Digitar "Antes de qualquer a$cedilha${til}o no servidor, explique o que vai fazer."
    Capturar '04-formulario.png'
    Tecla 0x09                 # de volta ao nome, onde Enter salva
    Tecla 0x0D
    Start-Sleep -Milliseconds 1500
    Capturar '05-bot-criado.png'

    # --- Cartão de aprovação: aprovar -------------------------------------------------
    Digitar '!comando ls -la /dados'
    Tecla 0x0D
    Start-Sleep -Milliseconds 1800
    Capturar '06-pedido-de-aprovacao.png'
    Clicar $aprovar[0] $aprovar[1]
    Start-Sleep -Milliseconds 2000
    Capturar '07-aprovado.png'

    # --- Mensagem longa no campo, resposta chegando e parar ---------------------------
    $frase = "Uma mensagem longa, com acentua$cedilha${til}o e v${agudo}rias palavras, para a resposta ainda estar chegando quando o bot${til}o de parar for apertado, at$e_agudo o fim. "
    Digitar ($frase * 14) 0
    Start-Sleep -Milliseconds 1500
    Capturar '08-mensagem-longa-no-campo.png'
    Tecla 0x0D
    Start-Sleep -Milliseconds 700
    Capturar '09-respondendo.png'
    Clicar $parar[0] $parar[1]
    Start-Sleep -Milliseconds 1500
    Capturar '10-resposta-parada.png'

    # --- Aviso do sistema com a janela minimizada --------------------------------------
    LimparAvisosDoSistema
    [JanelaDoApp]::ShowWindowAsync($script:janela, 6) | Out-Null      # minimizar
    Start-Sleep -Milliseconds 1200
    # Outro aparelho pareado manda o pedido que vai precisar de aprovação.
    $outro = Pedir 'POST' '/v1/parear' @{ codigo = (CodigoDePareamento); nome = 'Outro aparelho da prova' } $null
    # O pedido vai para um segundo bot, que nem está na tela: a conversa dele é nova, e o cartão cai no lugar conhecido.
    $bot = Pedir 'POST' '/v1/bots' @{ nome = 'Vigia' } $outro.token
    Pedir 'POST' "/v1/bots/$($bot.id)/turnos" @{ texto = '!comando cat /dados/segredo-da-prova.txt' } $outro.token | Out-Null
    Start-Sleep -Milliseconds 3000
    $avisos = AvisosDoSistema
    "avisos do sistema com a janela minimizada: $($avisos.Count)"
    $avisos | ForEach-Object { "  aviso: $_" }
    "algum aviso mostra o conteudo do pedido: $([bool]($avisos | Select-String -SimpleMatch 'segredo-da-prova'))"
    [JanelaDoApp]::ShowWindowAsync($script:janela, 9) | Out-Null      # restaurar
    Start-Sleep -Milliseconds 1800
    Capturar '11-de-volta-ao-app.png'
    Clicar $segundoBot[0] $segundoBot[1]
    Start-Sleep -Milliseconds 1500
    Capturar '11b-pedido-que-chegou-com-a-janela-minimizada.png'
    "avisos do sistema depois de voltar ao app: $(@(AvisosDoSistema).Count)"

    # --- Cartão de aprovação: negar -----------------------------------------------------
    Clicar $negar[0] $negar[1]
    Start-Sleep -Milliseconds 2000
    Capturar '12-negado.png'
    "pedidos ainda pendentes no servidor: $(@((Pedir 'GET' '/v1/aprovacoes' $null $outro.token).aprovacoes).Count)"
    "sessao no cofre do sistema depois de parear: $(NoCofre)"

    # --- O teclado nos botões do cartão: Tab, a borda de foco e Espaço ------------------
    Digitar '!comando date'
    Tecla 0x0D
    Start-Sleep -Milliseconds 1800
    Tecla 0x09                 # Tab: do campo de mensagem ao "Aprovar" do cartão
    Start-Sleep -Milliseconds 300
    Capturar '12b-teclado-no-aprovar.png'
    Tecla 0x09                 # e ao "Negar"
    Start-Sleep -Milliseconds 300
    Capturar '12c-teclado-no-negar.png'
    Tecla 0x20                 # Espaço aciona o botão em que o teclado está
    Start-Sleep -Milliseconds 1500
    Capturar '12d-negado-pelo-teclado.png'
    "pedidos pendentes depois do Espaco: $(@((Pedir 'GET' '/v1/aprovacoes' $null $outro.token).aprovacoes).Count)"

    # --- Conversa longa: as mensagens anteriores e o botão de descer ---------------------
    # 26 turnos são 52 mensagens, duas a mais do que cabe numa página.
    $arquivo = Pedir 'POST' '/v1/bots' @{ nome = 'Arquivo' } $outro.token
    for ($n = 1; $n -le 26; $n++) {
        Pedir 'POST' "/v1/bots/$($arquivo.id)/turnos" @{ texto = "mensagem $n da conversa longa" } $outro.token | Out-Null
        EsperarTurno $arquivo.id $outro.token
    }
    Clicar $terceiroBot[0] $terceiroBot[1]
    Start-Sleep -Milliseconds 1500
    Capturar '17-conversa-longa-aberta-no-fim.png'
    Rolar $meioDaConversa[0] $meioDaConversa[1] 60
    Capturar '18-no-comeco-com-carregar-anteriores.png'
    Clicar $carregarAnteriores[0] $carregarAnteriores[1]
    Start-Sleep -Milliseconds 1500
    Capturar '19-anteriores-carregadas.png'
    # Com a pessoa lendo lá em cima, chega mais uma resposta: a leitura fica onde estava.
    Pedir 'POST' "/v1/bots/$($arquivo.id)/turnos" @{ texto = "mais uma, com a pessoa lendo o come$($cedilha)o" } $outro.token | Out-Null
    EsperarTurno $arquivo.id $outro.token
    Start-Sleep -Milliseconds 800
    Capturar '20-novas-mensagens-sem-puxar-a-leitura.png'
    Clicar $descer[0] $descer[1]
    Start-Sleep -Milliseconds 1000
    Capturar '21-de-volta-ao-fim.png'

    # --- O quadro de tarefas: o ambiente criado pelo formulário da lateral ----------------
    $scout = @((Pedir 'GET' '/v1/bots' $null $outro.token).bots | Where-Object { $_.nome -eq 'Scout' })[0]
    Exigir ($scout -and $bot -and $arquivo) 'os tres bots da prova no servidor'
    Capturar '30-lateral-com-a-secao-de-ambientes.png'
    Clicar $novoAmbiente[0] $novoAmbiente[1]
    Start-Sleep -Milliseconds 800
    Digitar 'Obras do site'
    Capturar '31-formulario-de-ambiente.png'
    Tecla 0x0D
    Start-Sleep -Milliseconds 1500
    $ambientes = @((Pedir 'GET' '/v1/ambientes' $null $outro.token).ambientes)
    Exigir ($ambientes.Count -eq 1 -and $ambientes[0].nome -eq 'Obras do site') 'o ambiente criado pelo formulario no servidor'
    $ambiente = $ambientes[0]
    Capturar '32-quadro-vazio.png'

    # --- A tarefa do formulário: título comprido, bot, template e prioridade escolhidos nas listas
    $tituloLongo = "Revisar o contrato do servidor e do app para a tela do quadro, conferindo cada rota nova, cada limite e cada aprova$cedilha${til}o"
    Clicar $novaTarefa[0] $novaTarefa[1]
    Start-Sleep -Milliseconds 1000
    Digitar $tituloLongo
    Tecla 0x09                 # na descrição, Enter quebra a linha
    Digitar "Ler os esquemas em packages/core e comparar com o que o desktop envia."
    Tecla 0x0D
    Digitar "Anotar o que divergir, sem mexer no c$([char]0xF3)digo."
    Clicar $tarefaBotArquivo[0] $tarefaBotArquivo[1]
    Clicar $tarefaTemplateRevisor[0] $tarefaTemplateRevisor[1]
    Clicar $tarefaPrioridadeAlta[0] $tarefaPrioridadeAlta[1]
    Capturar '33-formulario-de-tarefa.png'
    Clicar $salvarTarefa[0] $salvarTarefa[1]
    Start-Sleep -Milliseconds 1500
    $tarefas = @((Pedir 'GET' "/v1/ambientes/$($ambiente.id)/tarefas" $null $outro.token).tarefas)
    $t1 = $tarefas[0]
    Exigir ($tarefas.Count -eq 1 -and $t1.titulo.StartsWith("Revisar o contrato do servidor e do app") -and $t1.titulo.Length -ge $tituloLongo.Length -and $t1.botId -eq $arquivo.id -and $t1.templateId -and $t1.prioridade -eq 2 -and $t1.coluna -eq 'backlog') 'a tarefa do formulario no Backlog, com o bot, o template e a prioridade escolhidos'
    Capturar '34-quadro-com-a-tarefa-nova.png'

    # --- Outro aparelho põe tarefas para rodar, e o quadro as mostra mudando de coluna ------
    # A primeira pede aprovação e é parada pelo botão do cartão: vai para Falhou.
    $t4 = NovaTarefa $ambiente.id $scout.id '!comando date' $outro.token
    MoverTarefa $t4.id 'pronta' $outro.token
    EsperarColuna $t4.id 'rodando' $outro.token
    EsperarPedidosDaTarefa $t4.id $outro.token 1
    Start-Sleep -Milliseconds 800
    Capturar '35-cartao-com-o-selo-de-espera-de-aprovacao.png'
    Clicar $pararDoCartao[0] $pararDoCartao[1]
    EsperarColuna $t4.id 'falhou' $outro.token
    Exigir ((Pedir 'GET' "/v1/tarefas/$($t4.id)" $null $outro.token).desfecho -eq 'parada') 'a tarefa parada pelo cartao no Falhou, com o desfecho "parada"'
    # A segunda conclui sozinha.
    $t3 = NovaTarefa $ambiente.id $scout.id "Resumir as $([char]0xFA)ltimas mudan$($cedilha)as do ambiente" $outro.token
    MoverTarefa $t3.id 'pronta' $outro.token
    EsperarColuna $t3.id 'concluida' $outro.token
    # A terceira, de um bot novo, pede aprovação e fica esperando; a quarta, do mesmo bot, espera a vez em Pronta.
    $relator = Pedir 'POST' '/v1/bots' @{ nome = 'Relator' } $outro.token
    $t2 = NovaTarefa $ambiente.id $relator.id '!comando ls -la /dados' $outro.token
    MoverTarefa $t2.id 'pronta' $outro.token
    EsperarColuna $t2.id 'rodando' $outro.token
    EsperarPedidosDaTarefa $t2.id $outro.token 1
    $t5 = NovaTarefa $ambiente.id $relator.id 'Conferir as mensagens de erro do formulario' $outro.token
    MoverTarefa $t5.id 'pronta' $outro.token
    EsperarColuna $t5.id 'pronta' $outro.token
    Start-Sleep -Milliseconds 1000
    Capturar '36-quadro-com-as-cinco-colunas.png'

    # --- A conversa do bot que roda a tarefa leva a ela, e o teclado aprova ---------------
    Clicar $quartoBot[0] $quartoBot[1]
    Start-Sleep -Milliseconds 1200
    Capturar '37-conversa-do-bot-com-a-tarefa.png'
    Clicar $abrirTarefaDoBot[0] $abrirTarefaDoBot[1]
    Start-Sleep -Milliseconds 1500
    Capturar '38-tarefa-aberta-com-o-pedido.png'
    Tecla 0x09                 # Tab: do campo ao "Aprovar" do cartão da tarefa
    Start-Sleep -Milliseconds 400
    Capturar '39-teclado-no-aprovar-da-tarefa.png'
    Tecla 0x20                 # Espaço aprova
    EsperarColuna $t2.id 'concluida' $outro.token
    EsperarColuna $t5.id 'concluida' $outro.token   # a que esperava a vez roda quando o bot fica livre
    Start-Sleep -Milliseconds 1200
    Capturar '40-tarefa-aprovada-pelo-teclado.png'
    "pedidos da tarefa depois do Espaco: $(@(PedidosPendentesDaTarefa $t2.id $outro.token).Count)"
    Clicar $voltarAoQuadro[0] $voltarAoQuadro[1]
    Start-Sleep -Milliseconds 800
    Capturar '41-quadro-depois-de-aprovar.png'

    # --- Arquivar pelo cartão, a lista de arquivadas e uma arquivada aberta --------------
    Clicar $arquivarDoCartao[0] $arquivarDoCartao[1]
    Start-Sleep -Milliseconds 1000
    $paginaArquivadas = Pedir 'GET' "/v1/ambientes/$($ambiente.id)/tarefas/arquivadas" $null $outro.token
    $arquivadas = @($paginaArquivadas.tarefas)
    Exigir ($arquivadas.Count -eq 1 -and $arquivadas[0].id -eq $t5.id -and -not $paginaArquivadas.temMais) 'a tarefa mais nova da coluna Concluida arquivada pelo botao do cartao, na rota paginada'
    Capturar '42-quadro-depois-de-arquivar.png'
    Clicar $cabecalhoArquivadas[0] $cabecalhoArquivadas[1]
    Start-Sleep -Milliseconds 1000
    Capturar '43-lista-de-arquivadas.png'
    Clicar $primeiraArquivada[0] $primeiraArquivada[1]
    Start-Sleep -Milliseconds 1500
    Capturar '44-arquivada-aberta.png'
    Tecla 0x1B                 # Esc fecha a arquivada, depois a lista
    Start-Sleep -Milliseconds 500
    Tecla 0x1B
    Start-Sleep -Milliseconds 500
    # Mais 50 arquivadas para ver a paginação ("Carregar mais") no pé da lista.
    for ($i = 1; $i -le 50; $i++) {
        $extra = NovaTarefa $ambiente.id $scout.id "Arquivo historico $i" $outro.token
        Pedir 'POST' "/v1/tarefas/$($extra.id)/arquivar" $null $outro.token | Out-Null
    }
    $pagina1 = Pedir 'GET' "/v1/ambientes/$($ambiente.id)/tarefas/arquivadas" $null $outro.token
    $ultimaDaPagina1 = $pagina1.tarefas[$pagina1.tarefas.Count - 1]
    $cursor = "$($ultimaDaPagina1.arquivadaEm)-$($ultimaDaPagina1.id)"
    $pagina2 = Pedir 'GET' "/v1/ambientes/$($ambiente.id)/tarefas/arquivadas?antes=$cursor" $null $outro.token
    Exigir (@($pagina1.tarefas).Count -eq 50 -and $pagina1.temMais -and @($pagina2.tarefas).Count -eq 1 -and $pagina2.tarefas[0].id -eq $t5.id -and -not $pagina2.temMais) 'as 51 arquivadas divididas em duas paginas pelo cursor do servidor'
    Clicar $cabecalhoArquivadas[0] $cabecalhoArquivadas[1]
    Start-Sleep -Milliseconds 1200
    Rolar $meioDaConversa[0] $meioDaConversa[1] -45
    Capturar '44b-arquivadas-com-carregar-mais.png'
    Tecla 0x1B
    Start-Sleep -Milliseconds 500

    # --- Templates: a lista, o formulário e os templates novos (juiz e bot revisor) ------
    Clicar $cabecalhoTemplates[0] $cabecalhoTemplates[1]
    Start-Sleep -Milliseconds 1000
    Capturar '45-templates.png'
    Clicar $novoTemplate[0] $novoTemplate[1]
    Start-Sleep -Milliseconds 800
    Digitar 'Documentador'
    Tecla 0x09
    Digitar "Escreva o que mudou, em portugu$([char]0xEA)s claro."
    Tecla 0x0D
    Digitar "N$($til)o mude nenhum arquivo de c$([char]0xF3)digo."
    Clicar $templatePeloJuiz[0] $templatePeloJuiz[1]   # a revisão "Pelo juiz", na lista do formulário
    Capturar '46-formulario-de-template.png'
    Clicar $salvarTemplate[0] $salvarTemplate[1]
    Start-Sleep -Milliseconds 1200
    $templates = @((Pedir 'GET' '/v1/templates' $null $outro.token).templates)
    $documentador = @($templates | Where-Object { $_.nome -eq 'Documentador' })
    Exigir ($templates.Count -eq 4 -and $documentador.Count -eq 1 -and $documentador[0].revisao -eq 'juiz') 'o template do formulario no servidor, ao lado dos tres de fabrica, pedindo a revisao do juiz'
    Capturar '47-template-criado.png'
    Clicar $novoTemplate[0] $novoTemplate[1]
    Start-Sleep -Milliseconds 800
    Digitar 'Revisado por bot'
    Tecla 0x09
    Digitar 'Revise a entrega antes de concluir.'
    Clicar $templatePeloBot[0] $templatePeloBot[1]     # a revisão "Pelo bot", que abre "Bot revisor" e "Template do revisor"
    Start-Sleep -Milliseconds 600
    Capturar '47b-formulario-de-template-por-bot.png'
    Clicar $nomeDoTemplate[0] $nomeDoTemplate[1]
    Tecla 0x0D                                         # Enter no Nome salva
    Start-Sleep -Milliseconds 1200
    $templates = @((Pedir 'GET' '/v1/templates' $null $outro.token).templates)
    $porBot = @($templates | Where-Object { $_.nome -eq 'Revisado por bot' })
    Exigir ($templates.Count -eq 5 -and $porBot.Count -eq 1 -and $porBot[0].revisao -eq 'bot' -and $porBot[0].revisorBotId -eq $scout.id) 'o template com bot revisor no servidor, apontando para o primeiro bot elegivel'
    Capturar '47c-template-por-bot-criado.png'
    Clicar $fecharTemplates[0] $fecharTemplates[1]
    Start-Sleep -Milliseconds 800

    # --- Rotinas: a lista, o formulário, ligar, rodar agora e o histórico ------------------
    # A rotina nova abre no ambiente aberto, com o bot selecionado na lateral e o fuso do sistema.
    Clicar $cabecalhoRotinas[0] $cabecalhoRotinas[1]
    Start-Sleep -Milliseconds 1000
    Capturar '58-rotinas-vazia.png'
    Clicar $novaRotina[0] $novaRotina[1]
    Start-Sleep -Milliseconds 800
    Digitar 'Conferir o site'
    Capturar '59-formulario-de-rotina-com-o-aviso-do-acesso.png'
    Tecla 0x0D                 # Enter no título salva
    Start-Sleep -Milliseconds 1200
    $rotinas = @((Pedir 'GET' '/v1/rotinas' $null $outro.token).rotinas)
    Exigir ($rotinas.Count -eq 1 -and $rotinas[0].titulo -eq 'Conferir o site' -and $rotinas[0].ambienteId -eq $ambiente.id -and $rotinas[0].frequencia -eq 'todo_dia' -and -not $rotinas[0].ligada) 'a rotina do formulario no servidor, no ambiente aberto, todo dia e desligada'
    "fuso da rotina nova: $($rotinas[0].fuso)"
    Clicar $ligarPrimeiraRotina[0] $ligarPrimeiraRotina[1]
    Start-Sleep -Milliseconds 1200
    $rotina = (Pedir 'GET' '/v1/rotinas' $null $outro.token).rotinas[0]
    Exigir ($rotina.ligada -and $rotina.proximoDisparo -gt 0) 'a rotina ligada pelo botao da linha, com o proximo horario'
    Capturar '60-rotina-ligada.png'
    Clicar $primeiraRotina[0] $primeiraRotina[1]
    Start-Sleep -Milliseconds 1200
    Clicar $rodarRotina[0] $rodarRotina[1]
    Start-Sleep -Milliseconds 1500
    $execucoes = @((Pedir 'GET' "/v1/rotinas/$($rotina.id)/execucoes" $null $outro.token).execucoes)
    Exigir ($execucoes.Count -eq 1 -and $execucoes[0].origem -eq 'agora' -and $execucoes[0].resultado -eq 'criada' -and $execucoes[0].tarefaId) 'o "Rodar agora" no historico da rotina, com a tarefa criada'
    Exigir ((Pedir 'GET' '/v1/rotinas' $null $outro.token).rotinas[0].proximoDisparo -eq $rotina.proximoDisparo) 'o "Rodar agora" sem mexer no proximo horario'
    # A tarefa da rotina roda e termina antes dos passos seguintes, que contam as colunas.
    EsperarColuna $execucoes[0].tarefaId 'concluida' $outro.token
    Capturar '61-rotina-aberta-depois-de-rodar.png'
    Rolar $meioDaConversa[0] $meioDaConversa[1] -20
    Capturar '62-historico-da-rotina.png'
    Tecla 0x1B                 # Esc fecha o formulário, e depois a tela
    Start-Sleep -Milliseconds 500
    Clicar $ligarPrimeiraRotina[0] $ligarPrimeiraRotina[1]   # desligada, a rotina não dispara durante a prova
    Start-Sleep -Milliseconds 1000
    Exigir (-not (Pedir 'GET' '/v1/rotinas' $null $outro.token).rotinas[0].ligada) 'a rotina desligada pelo botao da linha'
    Tecla 0x1B
    Start-Sleep -Milliseconds 600

    # --- A revisão: o juiz reprova duas vezes, a tarefa espera a pessoa, e ela aprova a entrega ---
    # A marca na descrição é o que faz o juiz simulado reprovar. Aprovada, a tarefa sai da coluna
    # Revisão, que some: os passos seguintes encontram o quadro com as colunas de antes. A revisão
    # para na pessoa com a janela minimizada: o sistema avisa, só com o nome do bot.
    LimparAvisosDoSistema
    [JanelaDoApp]::ShowWindowAsync($script:janela, 6) | Out-Null      # minimizar
    Start-Sleep -Milliseconds 1200
    $t7 = Pedir 'POST' "/v1/ambientes/$($ambiente.id)/tarefas" @{ botId = $scout.id; templateId = $documentador[0].id; titulo = 'Escrever as notas da versao'; descricao = 'Liste o que mudou. !juiz reprovada' } $outro.token
    MoverTarefa $t7.id 'pronta' $outro.token
    EsperarDesfecho $t7.id 'revisao' 'revisao_sem_acordo' $outro.token
    Start-Sleep -Milliseconds 2000
    $avisos = @(AvisosDoSistema)
    "avisos do sistema com a revisao parada na pessoa e a janela minimizada: $($avisos.Count)"
    $avisos | ForEach-Object { "  aviso: $_" }
    Exigir ($avisos.Count -eq 1 -and $avisos[0] -like 'Scout espera a sua revis*') 'um aviso do sistema, com o nome do bot, para a revisao que parou na pessoa'
    Exigir (-not ($avisos | Select-String -SimpleMatch 'notas da versao') -and -not ($avisos | Select-String -SimpleMatch 'Liste')) 'o aviso da revisao sem o titulo nem a descricao da tarefa'
    [JanelaDoApp]::ShowWindowAsync($script:janela, 9) | Out-Null      # restaurar
    Start-Sleep -Milliseconds 1800
    "avisos do sistema depois de voltar ao app: $(@(AvisosDoSistema).Count)"
    Capturar '53-quadro-com-a-coluna-revisao.png'
    # A lista "Precisa de você", na ordem da rota do servidor, e o clique na linha da revisão, que
    # abre a tarefa como o clique no cartão.
    $pendencias = @((Pedir 'GET' '/v1/pendencias' $null $outro.token).pendencias)
    "pendencias no servidor: $(($pendencias | ForEach-Object { $_.tipo }) -join ', ')"
    $linhaDaRevisao = [array]::IndexOf(@($pendencias | ForEach-Object { $_.tarefaId }), $t7.id)
    Exigir ($linhaDaRevisao -ge 0 -and $pendencias[$linhaDaRevisao].tipo -eq 'revisao') 'a revisao da tarefa na lista do servidor'
    Clicar $precisaDeVoce[0] $precisaDeVoce[1]
    Start-Sleep -Milliseconds 800
    Capturar '53a-precisa-de-voce.png'
    # A conta que a tarefa aberta mostra: duas tentativas e duas revisões do juiz, quatro turnos do
    # motor simulado, que informa em cada um 0,015625 dólar, 12 tokens de entrada e 8 de saída.
    $gasto = (Pedir 'GET' "/v1/tarefas/$($t7.id)" $null $outro.token).gasto
    Exigir ($gasto.duracaoMs -gt 0 -and $gasto.custoUsd -eq 0.0625 -and $gasto.tokensEntrada -eq 48 -and $gasto.tokensSaida -eq 32) 'a conta da tarefa reprovada duas vezes, com os quatro turnos somados'
    Clicar $primeiraPendencia[0] ($primeiraPendencia[1] + $linhaDaRevisao * $entrePendencias)
    Start-Sleep -Milliseconds 1500
    Capturar '54-tarefa-em-revisao-esperando-a-pessoa.png'
    # A tarefa abre no fim da conversa: o histórico, com o comentário de cada revisão, fica no alto.
    Rolar $meioDaConversa[0] $meioDaConversa[1] 60
    Capturar '54b-historico-com-o-comentario-do-revisor.png'
    Clicar $aprovarEntrega[0] $aprovarEntrega[1]
    EsperarColuna $t7.id 'concluida' $outro.token
    Exigir ((Pedir 'GET' "/v1/tarefas/$($t7.id)" $null $outro.token).tentativas -eq 2) 'a entrega aprovada pela pessoa em Concluida, depois de duas tentativas'
    Start-Sleep -Milliseconds 1200
    Capturar '55-entrega-aprovada-pela-pessoa.png'
    Clicar $voltarAoQuadro[0] $voltarAoQuadro[1]
    Start-Sleep -Milliseconds 800
    Capturar '56-quadro-sem-a-coluna-revisao.png'

    # --- A conta de uma tarefa de que o motor não informou nada ---------------------------
    # A tarefa parada pelo cartão está em Falhou: o servidor mediu a duração da tentativa, e o motor
    # simulado não informa custo nem tokens no turno parado. A tela diz isso, e não zero.
    $gasto = (Pedir 'GET' "/v1/tarefas/$($t4.id)" $null $outro.token).gasto
    Exigir ($gasto.duracaoMs -gt 0 -and $null -eq $gasto.custoUsd -and $null -eq $gasto.tokensEntrada -and $null -eq $gasto.tokensSaida) 'a conta da tarefa parada, com a duracao e sem custo nem tokens'
    Clicar $cartaoFalhou[0] $cartaoFalhou[1]
    Start-Sleep -Milliseconds 1500
    Capturar '57-conta-da-tarefa-sem-custo-nem-tokens.png'
    Tecla 0x1B                 # Esc fecha a tarefa
    Start-Sleep -Milliseconds 600

    # --- Integrações Google: prévia OAuth PKCE, permissões por bot e selo no cabeçalho ----
    Clicar $primeiroBot[0] $primeiroBot[1]
    Start-Sleep -Milliseconds 1000
    Clicar $googleCabecalho[0] $googleCabecalho[1]
    Start-Sleep -Milliseconds 1200
    Capturar '65-integracoes-google.png'
    Clicar $googleOAuthGmailEscrita[0] $googleOAuthGmailEscrita[1]
    Clicar $googleOAuthAgendaLeitura[0] $googleOAuthAgendaLeitura[1]
    Rolar $meioDaConversa[0] $meioDaConversa[1] -40
    Capturar '66-google-previa-escopos.png'
    Clicar $googlePrepararOAuth[0] $googlePrepararOAuth[1]
    Start-Sleep -Milliseconds 1200
    Rolar $meioDaConversa[0] $meioDaConversa[1] -40
    Capturar '67-google-oauth-pendente.png'
    Clicar $googleCancelarOAuth[0] $googleCancelarOAuth[1]
    Start-Sleep -Milliseconds 600
    Rolar $meioDaConversa[0] $meioDaConversa[1] -40
    Clicar $googleBotGmailEscrita[0] $googleBotGmailEscrita[1]
    Clicar $googleBotAgendaLeitura[0] $googleBotAgendaLeitura[1]
    Clicar $googleSalvarPermissoes[0] $googleSalvarPermissoes[1]
    Start-Sleep -Milliseconds 1200
    $permScout = @((Pedir 'GET' "/v1/bots/$($scout.id)/integracoes/google" $null $outro.token).permissoes)
    $permVigia = @((Pedir 'GET' "/v1/bots/$($bot.id)/integracoes/google" $null $outro.token).permissoes)
    $gmailScout = @($permScout | Where-Object { $_.servico -eq 'gmail' })[0]
    $agendaScout = @($permScout | Where-Object { $_.servico -eq 'calendar' })[0]
    Exigir ($gmailScout -and -not $gmailScout.leitura -and $gmailScout.escrita -and $agendaScout -and $agendaScout.leitura -and -not $agendaScout.escrita) 'as permissoes Google de escrita no Gmail e leitura na Agenda salvas no servidor para o Scout'
    Exigir (@($permVigia | Where-Object { $_.leitura -or $_.escrita }).Count -eq 0) 'nenhuma permissao Google vazada para outro bot'
    $botsDepois = @((Pedir 'GET' '/v1/bots' $null $outro.token).bots)
    $scoutGoogle = @($botsDepois | Where-Object { $_.id -eq $scout.id })[0]
    $vigiaGoogle = @($botsDepois | Where-Object { $_.id -eq $bot.id })[0]
    Exigir ((@($scoutGoogle.servicosGoogle) -join ',') -eq 'gmail,calendar' -and $null -eq $vigiaGoogle.servicosGoogle) 'servicosGoogle devolvido apenas no Scout'
    Capturar '68-google-permissoes-salvas.png'
    Tecla 0x1B
    Start-Sleep -Milliseconds 600
    Capturar '69-cabecalho-com-servicos-google.png'

    # Uma última tarefa pede aprovação e fica esperando, para a prova do tema claro ter um cartão.
    $t6 = NovaTarefa $ambiente.id $relator.id '!comando date' $outro.token
    MoverTarefa $t6.id 'pronta' $outro.token
    EsperarColuna $t6.id 'rodando' $outro.token
    EsperarPedidosDaTarefa $t6.id $outro.token 1

    # --- Fechar e reabrir, agora no tema claro: a sessão volta do cofre -----------------
    FecharApp
    AbrirApp 'claro'
    Start-Sleep -Milliseconds 1500
    Capturar '13-reaberto-no-tema-claro.png'
    Clicar $novoBot[0] $novoBot[1]
    Start-Sleep -Milliseconds 800
    Capturar '14-formulario-no-tema-claro.png'
    Tecla 0x1B                 # Esc fecha o formulário
    Start-Sleep -Milliseconds 500
    # A tela "Motores" abre pelo botão da lateral e dela abre "Integrações Google"; Esc fecha.
    Clicar $motores[0] $motores[1]
    Start-Sleep -Milliseconds 800
    Capturar '14a-motores-no-tema-claro.png'
    Clicar $motoresGoogle[0] $motoresGoogle[1]
    Start-Sleep -Milliseconds 1200
    Capturar '14e-integracoes-google-no-tema-claro.png'
    Rolar $meioDaConversa[0] $meioDaConversa[1] -40
    Capturar '14f-permissoes-google-no-tema-claro.png'
    Tecla 0x1B
    Start-Sleep -Milliseconds 500
    # A barra recolhe para os fantasminhas e abre de novo, com o "Desparear" no lugar de sempre.
    Clicar $recolherBarra[0] $recolherBarra[1]
    Start-Sleep -Milliseconds 800
    Capturar '14b-barra-recolhida.png'
    Clicar $abrirBarra[0] $abrirBarra[1]
    Start-Sleep -Milliseconds 800
    Capturar '14c-barra-aberta-de-novo.png'
    # A lista "Precisa de você" no tema claro, com o pedido da última tarefa; Esc a fecha.
    Clicar $precisaDeVoce[0] $precisaDeVoce[1]
    Start-Sleep -Milliseconds 800
    Capturar '14d-precisa-de-voce-no-tema-claro.png'
    Tecla 0x1B
    Start-Sleep -Milliseconds 500

    # --- O quadro no tema claro: as colunas, a tarefa com o pedido, os templates e o formulário
    Clicar $primeiroAmbiente[0] $primeiroAmbiente[1]
    Start-Sleep -Milliseconds 1500
    Capturar '48-quadro-no-tema-claro.png'
    Clicar $cartaoRodando[0] $cartaoRodando[1]
    Start-Sleep -Milliseconds 1500
    Capturar '49-tarefa-no-tema-claro.png'
    Tecla 0x09                 # Tab: ao "Aprovar" do cartão da tarefa
    Start-Sleep -Milliseconds 400
    Capturar '50-teclado-no-aprovar-no-tema-claro.png'
    Tecla 0x1B                 # Esc fecha a tarefa
    Start-Sleep -Milliseconds 600
    Clicar $cabecalhoTemplates[0] $cabecalhoTemplates[1]
    Start-Sleep -Milliseconds 1000
    Capturar '51-templates-no-tema-claro.png'
    Tecla 0x1B
    Start-Sleep -Milliseconds 600
    Clicar $cabecalhoRotinas[0] $cabecalhoRotinas[1]
    Start-Sleep -Milliseconds 1000
    Capturar '63-rotinas-no-tema-claro.png'
    Tecla 0x1B
    Start-Sleep -Milliseconds 600
    Clicar $novaTarefa[0] $novaTarefa[1]
    Start-Sleep -Milliseconds 1000
    Capturar '52-formulario-de-tarefa-no-tema-claro.png'
    Tecla 0x1B
    Start-Sleep -Milliseconds 500
    "pedidos pendentes da ultima tarefa, que a prova nao decidiu: $(@(PedidosPendentesDaTarefa $t6.id $outro.token).Count)"

    # Três bots inteiros e dois ambientes na altura mínima. Voltar ao tamanho dos cliques.
    $null = Pedir 'POST' '/v1/ambientes' @{ nome = 'Segundo ambiente' } $outro.token
    Clicar 120 85
    RedimensionarJanelaDaProva 640 420
    Capturar '64-lateral-compacta.png'
    RedimensionarJanelaDaProva 980 680

    # --- Desparear com o servidor fora do ar: a tela diz que o acesso pode continuar -----
    $ativosAntesDeDesparear = AparelhosAtivos
    "aparelhos ativos no servidor antes de desparear: $ativosAntesDeDesparear"
    PararServidor
    Clicar $desparear[0] $desparear[1]
    # No Windows, a conexão recusada só falha depois de uns dois segundos de novas tentativas.
    Start-Sleep -Milliseconds 4000
    Capturar '15-despareado-sem-servidor.png'
    "sessao no cofre do sistema depois de desparear: $(NoCofre)"

    # --- O servidor volta, e "Tentar de novo" termina o despareamento -------------------
    SubirServidor
    Clicar $tentarDesparear[0] $tentarDesparear[1]
    Start-Sleep -Milliseconds 1500
    Capturar '16-despareamento-confirmado.png'
    $ativosDepoisDeTentar = AparelhosAtivos
    "aparelhos ativos no servidor depois de tentar de novo: $ativosDepoisDeTentar"
    Exigir ($ativosDepoisDeTentar -eq ($ativosAntesDeDesparear - 1)) 'o Tentar de novo revogou o aparelho no servidor'
    "app vivo no fim: $(-not $script:app.HasExited)"
    "capturas em: $saida"
}
finally {
    FecharApp
    PararServidor
    Start-Sleep -Milliseconds 500
    # Só a pasta de dados que este script criou, dentro da pasta de saída dele.
    Remove-Item -Recurse -Force $dados -ErrorAction SilentlyContinue
    # E só o item que esta execução criou no cofre, se o desparear não chegou a apagá-lo.
    ApagarDoCofre
    # Os avisos do build de desenvolvimento, e o registro da identidade dele, se não existia antes.
    LimparAvisosDoSistema
    if (-not $registroJaExistia -and (Test-Path $registroDaIdentidade)) { Remove-Item -Recurse -Force $registroDaIdentidade -Confirm:$false }
    Remove-Item Env:AWIKA_HOST, Env:AWIKA_PORTA, Env:AWIKA_PORTA_GANCHO, Env:AWIKA_DADOS, Env:AWIKA_MOTOR, Env:AWIKA_GOOGLE_CLIENT_ID, Env:NODE_ENV, Env:AWIKA_COFRE_DE_PROVA, Env:AWIKA_TEMA -ErrorAction SilentlyContinue
}
