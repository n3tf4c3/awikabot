// As janelas do app na tela: camada, posição e tamanho, em pontos da tela. O ícone na barra de
// menus não aparece aqui: no macOS 26 quem o desenha é o sistema (ver menu.swift).
import CoreGraphics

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
    achadas += 1
    print("janela: camada \(camada); x \(Int(limites.minX)); y \(Int(limites.minY)); largura \(Int(limites.width)); altura \(Int(limites.height))")
}
print("janelas do app na tela: \(achadas)")
