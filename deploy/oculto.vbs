' Roda um script do PowerShell sem abrir janela, para as tarefas agendadas: o -WindowStyle Hidden
' do proprio PowerShell ainda pisca o console. Cada argumento vai entre aspas, e o codigo de saida
' do script volta para o agendador.
'
'   wscript.exe //B //NoLogo oculto.vbs <script.ps1> [argumentos]
Option Explicit
Dim argumentos, shell, powershell, comando, i
Set argumentos = WScript.Arguments
If argumentos.Count < 1 Then WScript.Quit 64
Set shell = CreateObject("WScript.Shell")
powershell = shell.ExpandEnvironmentStrings("%SystemRoot%") & "\System32\WindowsPowerShell\v1.0\powershell.exe"
comando = """" & powershell & """ -NoProfile -NonInteractive -ExecutionPolicy Bypass -File """ & argumentos(0) & """"
For i = 1 To argumentos.Count - 1
    comando = comando & " """ & argumentos(i) & """"
Next
WScript.Quit shell.Run(comando, 0, True)
