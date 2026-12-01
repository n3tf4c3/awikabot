// Manda teclas, como uma pessoa digitando:
//   swift teclas.swift <pid> "texto" "<tab>" "outro texto" "<enter>"
// Com o pid de um processo, as teclas vão para ele; com 0, vão para o sistema, como as do teclado
// de verdade (é assim que se anda num menu aberto). O texto vai como caracteres; <tab>, <enter>,
// <baixo>, <esc>, <espaco>, <cmd-a>, <cmd-c>, <cmd-v>, <cmd-w> e <cmd-q> vão como teclas.
import CoreGraphics
import Foundation

let argumentos = CommandLine.arguments
guard argumentos.count >= 3, let processo = pid_t(argumentos[1]) else {
    print("uso: teclas.swift <pid | 0> <texto | <tecla>>...")
    exit(2)
}
let fonte = CGEventSource(stateID: .hidSystemState)

func mandar(_ evento: CGEvent) {
    if processo == 0 { evento.post(tap: .cghidEventTap) } else { evento.postToPid(processo) }
}

func tecla(_ codigo: CGKeyCode, _ modificadores: CGEventFlags = []) {
    for baixando in [true, false] {
        guard let evento = CGEvent(keyboardEventSource: fonte, virtualKey: codigo, keyDown: baixando) else { continue }
        evento.flags = modificadores
        mandar(evento)
        usleep(40_000)
    }
}

func texto(_ conteudo: String) {
    for unidade in conteudo.utf16 {
        var caractere = unidade
        for baixando in [true, false] {
            guard let evento = CGEvent(keyboardEventSource: fonte, virtualKey: 0, keyDown: baixando) else { continue }
            evento.keyboardSetUnicodeString(stringLength: 1, unicodeString: &caractere)
            mandar(evento)
            usleep(25_000)
        }
    }
}

for parte in argumentos.dropFirst(2) {
    switch parte {
    case "<tab>": tecla(48)
    case "<enter>": tecla(36)
    case "<baixo>": tecla(125)
    case "<esc>": tecla(53)
    case "<espaco>": tecla(49)
    case "<cmd-a>": tecla(0, .maskCommand)
    case "<cmd-c>": tecla(8, .maskCommand)
    case "<cmd-v>": tecla(9, .maskCommand)
    case "<cmd-w>": tecla(13, .maskCommand)
    case "<cmd-q>": tecla(12, .maskCommand)
    default: texto(parte)
    }
    usleep(150_000)
}
print("teclas mandadas \(processo == 0 ? "ao sistema" : "ao processo \(processo)")")
