; Instalador do awikabot para Windows, feito com o Inno Setup 6.
;
; Quem roda este roteiro e o empacotar.ps1, que passa a versao, a pasta com os arquivos e a
; pasta de saida. Os textos deste arquivo vao sem acento: o Inno Setup le arquivo sem BOM como
; ANSI.
;
; O que o instalador faz: instala so para o usuario, sem pedir administrador, em
; %LOCALAPPDATA%\Programs\awikabot; cria o atalho do Menu Iniciar com a identidade do app, para
; o aviso do sistema sair com o nome e o icone dele. Nao mexe em PATH, firewall nem servicos, e
; nao grava a inicializacao do Windows: o "Abrir com o Windows" e o app quem grava, a pedido da
; pessoa, pelo menu do icone na bandeja.
;
; O que a desinstalacao faz: confere se o app esta aberto, talvez so na bandeja, e pede para
; sair dele; chama o app para esvaziar o cofre de credenciais; tira os arquivos, o atalho, o
; registro da identidade, o "Abrir com o Windows" e a pasta de dados do app.

#ifndef Versao
  #error Informe a versao: /DVersao=x.y.z
#endif
#ifndef Origem
  #error Informe a pasta com os arquivos do pacote: /DOrigem=...
#endif
#ifndef Saida
  #error Informe a pasta de saida: /DSaida=...
#endif

; A versao do Inno Setup que montou este instalador vai para um arquivo ao lado dele. Os arquivos
; do compilador nao trazem a propria versao; quem a sabe e o pre-processador. O empacotar.ps1 le
; o arquivo, grava a versao no build-info.json e o apaga.
#expr SaveStringToFile(AddBackslash(Saida) + "inno-setup.txt", DecodeVer(Ver), 0, 0)

; Com /DAssinatura, quem assina e o proprio compilador, com a ferramenta que o empacotar.ps1
; define na linha de comando (/Sawikabot=...). Assim saem assinados tambem o desinstalador e a
; copia do programa de instalacao que o instalador extrai e roda. Assinar so o arquivo final,
; depois de compilar, deixa essas partes sem assinatura, e o Smart App Control as bloqueia.
; O pacote que vai ser assinado so sai da versao fixada do Inno Setup: para antes de assinar.
#ifdef Assinatura
  #ifdef InnoSetupExigido
    #if DecodeVer(Ver) != InnoSetupExigido
      #error O pacote que vai ser assinado sai de outra versao do Inno Setup (comum.ps1)
    #endif
  #endif
#endif

; A identidade do app para o Windows, a mesma de IDENTIDADE em crates/app/src/janela.rs.
#define Identidade "awikabot.desktop"

[Setup]
; Fixo para sempre: e por ele que uma versao nova reconhece a instalada.
AppId={{AB471C1B-1030-437C-B84B-2CBEDD0EC6C8}
AppName=awikabot
AppVersion={#Versao}
AppVerName=awikabot {#Versao}
AppPublisher=awikabot
DefaultDirName={localappdata}\Programs\awikabot
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.19041
OutputDir={#Saida}
OutputBaseFilename=awikabot-{#Versao}-windows-x64
SetupIconFile=..\..\crates\app\recursos\awikabot.ico
UninstallDisplayIcon={app}\awikabot.exe
UninstallDisplayName=awikabot
VersionInfoVersion={#Versao}.0
VersionInfoProductName=awikabot
VersionInfoProductTextVersion={#Versao}
VersionInfoDescription=Instalador do awikabot
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
ShowLanguageDialog=no
; Numa atualizacao, o instalador pede ao app aberto para fechar antes de trocar o executavel.
CloseApplications=yes
RestartApplications=no
#ifdef Assinatura
SignTool=awikabot
SignedUninstaller=yes
#endif

[Languages]
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"

[Files]
Source: "{#Origem}\awikabot.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Origem}\LICENSE.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Origem}\LICENCAS-DE-TERCEIROS.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\awikabot"; Filename: "{app}\awikabot.exe"; AppUserModelID: "{#Identidade}"

[Registry]
; O app grava esta chave ao mostrar o primeiro aviso do sistema; ela sai com a desinstalacao.
Root: HKCU; Subkey: "Software\Classes\AppUserModelId\{#Identidade}"; Flags: dontcreatekey uninsdeletekey
; O "Abrir com o Windows", que o app grava se a pessoa pedir. A instalacao nao cria nada aqui; a
; desinstalacao tira o valor, com o nome da identidade (inicializacao.rs).
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: none; ValueName: "{#Identidade}"; Flags: dontcreatekey uninsdeletevalue

[UninstallDelete]
; A pasta de dados do app: as preferencias e os pacotes que o atualizador baixou.
Type: filesandordirs; Name: "{localappdata}\awikabot"

[Run]
; Na instalacao comum, a pessoa escolhe abrir o app no fim.
Filename: "{app}\awikabot.exe"; Description: "{cm:LaunchProgram,awikabot}"; Flags: nowait postinstall skipifsilent
; Na atualizacao pedida pelo proprio app, que roda em silencio com /REABRIR=1, o app volta sozinho.
Filename: "{app}\awikabot.exe"; Flags: nowait; Check: DeveReabrir

[UninstallRun]
; Sem isto, o token deste computador ficaria no cofre do Windows depois de o app ir embora.
Filename: "{app}\awikabot.exe"; Parameters: "--esquecer-sessao"; RunOnceId: "EsquecerSessao"; Flags: runhidden

[Code]
function DeveReabrir: Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:REABRIR|0}') = '1');
end;

// Com o app aberto o Windows nao deixa apagar o executavel, e a desinstalacao ficaria pela
// metade. O app cria um objeto com o nome da identidade enquanto esta aberto, tambem quando so o
// icone esta na bandeja.
function InitializeUninstall: Boolean;
begin
  Result := True;
  while CheckForMutexes('{#Identidade}') do
  begin
    if UninstallSilent then
    begin
      Result := False;
      Exit;
    end;
    if MsgBox('O awikabot esta aberto, talvez so com o icone na bandeja. Saia pelo menu do icone (Sair) e escolha OK para continuar a desinstalacao.', mbInformation, MB_OKCANCEL) <> IDOK then
    begin
      Result := False;
      Exit;
    end;
  end;
end;
