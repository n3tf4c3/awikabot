// Manda teclas ao processo do app, como uma pessoa digitando:
//   swift teclas.swift <pid> "texto" "<tab>" "outro texto" "<enter>"
// O texto vai como caracteres; <tab> e <enter> vão como teclas.
import CoreGraphics
import Foundation

let argumentos = CommandLine.arguments
guard argumentos.count >= 3, let processo = pid_t(argumentos[1]) else {
    print("uso: teclas.swift <pid> <texto | <tab> | <enter>>...")
    exit(2)
}
let fonte = CGEventSource(stateID: .hidSystemState)

func tecla(_ codigo: CGKeyCode) {
    for baixando in [true, false] {
        guard let evento = CGEvent(keyboardEventSource: fonte, virtualKey: codigo, keyDown: baixando) else { continue }
        evento.postToPid(processo)
        usleep(40_000)
    }
}

func texto(_ conteudo: String) {
    for unidade in conteudo.utf16 {
        var caractere = unidade
        for baixando in [true, false] {
            guard let evento = CGEvent(keyboardEventSource: fonte, virtualKey: 0, keyDown: baixando) else { continue }
            evento.keyboardSetUnicodeString(stringLength: 1, unicodeString: &caractere)
            evento.postToPid(processo)
            usleep(25_000)
        }
    }
}

for parte in argumentos.dropFirst(2) {
    switch parte {
    case "<tab>": tecla(48)
    case "<enter>": tecla(36)
    default: texto(parte)
    }
}
print("teclas mandadas ao processo \(processo)")
