// Um clique do mouse num ponto da tela, em pontos, como o de uma pessoa:
//   swift clicar.swift <x> <y>
import CoreGraphics
import Foundation

let argumentos = CommandLine.arguments
guard argumentos.count == 3, let x = Double(argumentos[1]), let y = Double(argumentos[2]) else {
    print("uso: clicar.swift <x> <y>")
    exit(2)
}
let ponto = CGPoint(x: x, y: y)
let fonte = CGEventSource(stateID: .hidSystemState)
for tipo in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
    guard let evento = CGEvent(mouseEventSource: fonte, mouseType: tipo, mouseCursorPosition: ponto, mouseButton: .left) else { continue }
    evento.post(tap: .cghidEventTap)
    usleep(80_000)
}
print("clique em \(Int(x)), \(Int(y))")
