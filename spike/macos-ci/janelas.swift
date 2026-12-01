// As janelas do app na tela: camada, posição e tamanho, em pontos da tela. A camada 0 é a janela
// do app; a 25 é a do ícone na barra de menus.
//   swift janelas.swift            lista as janelas
//   swift janelas.swift icone      só o meio do ícone na barra de menus: "x y", ou nada
import CoreGraphics

let soOIcone = CommandLine.arguments.dropFirst().first == "icone"
let lista = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
var achadas = 0
for janela in lista {
    let dono = janela[kCGWindowOwnerName as String] as? String ?? ""
    guard dono.lowercased().contains("awikabot") else { continue }
    let camada = janela[kCGWindowLayer as String] as? Int ?? -1
    var limites = CGRect.zero
    if let valor = janela[kCGWindowBounds as String] {
        limites = CGRect(dictionaryRepresentation: valor as! CFDictionary) ?? .zero
    }
    if soOIcone {
        if camada == 25 {
            print("\(Int(limites.midX)) \(Int(limites.midY))")
            break
        }
        continue
    }
    achadas += 1
    print("janela: camada \(camada); x \(Int(limites.minX)); y \(Int(limites.minY)); largura \(Int(limites.width)); altura \(Int(limites.height))")
}
if !soOIcone { print("janelas do app na tela: \(achadas)") }
