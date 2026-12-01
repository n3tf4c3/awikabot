// O mouse na janela do app, como o de uma pessoa:
//   swift clique.swift <pid> <x> <y> [<x> <y>...]   clica em cada ponto
//   swift clique.swift <pid> rolar <x> <y> <n>     gira a roda n vezes sobre o ponto; positivo sobe
// Os pontos contam da quina de cima, à esquerda, da área de dentro da janela, sem a barra do
// título: são as coordenadas da prova visual do Windows. A janela abre com 980 por 680 pontos de
// conteúdo, e a barra é o que passa disso na altura. O mouse é o do sistema: o app tem de estar na
// frente, com a janela à vista.
import CoreGraphics
import Foundation

let argumentos = CommandLine.arguments
guard argumentos.count >= 4, let processo = pid_t(argumentos[1]) else {
    print("uso: clique.swift <pid> <x> <y>... | rolar <x> <y> <n>")
    exit(2)
}

/// A janela principal do app: a maior da camada das janelas comuns.
func janelaDoApp() -> CGRect? {
    let lista = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    return lista
        .filter { ($0[kCGWindowOwnerPID as String] as? Int) == Int(processo) && ($0[kCGWindowLayer as String] as? Int) == 0 }
        .compactMap { janela -> CGRect? in
            guard let valor = janela[kCGWindowBounds as String] else { return nil }
            return CGRect(dictionaryRepresentation: valor as! CFDictionary)
        }
        .max { $0.width * $0.height < $1.width * $1.height }
}

guard let limites = janelaDoApp() else {
    print("clique: a janela do app nao esta na tela")
    exit(1)
}
var barra = limites.height - 680
if barra < 0 || barra > 100 {
    print("clique: a janela nao esta no tamanho de abertura (\(Int(limites.width)) x \(Int(limites.height))); a barra do titulo conta como 28")
    barra = 28
}
func naTela(_ x: Double, _ y: Double) -> CGPoint {
    CGPoint(x: limites.minX + x, y: limites.minY + barra + y)
}

let fonte = CGEventSource(stateID: .hidSystemState)

func mouse(_ tipo: CGEventType, _ ponto: CGPoint) {
    guard let evento = CGEvent(mouseEventSource: fonte, mouseType: tipo, mouseCursorPosition: ponto, mouseButton: .left) else { return }
    if tipo != .mouseMoved {
        evento.setIntegerValueField(.mouseEventClickState, value: 1)
    }
    evento.post(tap: .cghidEventTap)
}

if argumentos[2] == "rolar" {
    guard argumentos.count >= 6, let x = Double(argumentos[3]), let y = Double(argumentos[4]), let vezes = Int32(argumentos[5]) else {
        print("uso: clique.swift <pid> rolar <x> <y> <n>")
        exit(2)
    }
    let ponto = naTela(x, y)
    mouse(.mouseMoved, ponto)
    usleep(150_000)
    for _ in 0..<abs(vezes) {
        guard let evento = CGEvent(scrollWheelEvent2Source: fonte, units: .line, wheelCount: 1, wheel1: vezes > 0 ? 3 : -3, wheel2: 0, wheel3: 0) else { continue }
        evento.location = ponto
        evento.post(tap: .cghidEventTap)
        usleep(30_000)
    }
    print("roda girada \(vezes) vezes em (\(Int(x)), \(Int(y))) da janela")
} else {
    var resto = Array(argumentos.dropFirst(2))
    while resto.count >= 2 {
        guard let x = Double(resto[0]), let y = Double(resto[1]) else {
            print("clique: coordenada que nao e numero: \(resto[0]) \(resto[1])")
            exit(2)
        }
        resto.removeFirst(2)
        let ponto = naTela(x, y)
        mouse(.mouseMoved, ponto)
        usleep(100_000)
        mouse(.leftMouseDown, ponto)
        usleep(60_000)
        mouse(.leftMouseUp, ponto)
        usleep(300_000)
        print("clique em (\(Int(x)), \(Int(y))) da janela: (\(Int(ponto.x)), \(Int(ponto.y))) da tela, barra do titulo de \(Int(barra))")
    }
}
