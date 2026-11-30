// As janelas do app na tela: dono, processo, posição e tamanho. O título só vem com a
// permissão de gravar a tela.
import CoreGraphics

let lista = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
var achadas = 0
for janela in lista {
    let dono = janela[kCGWindowOwnerName as String] as? String ?? ""
    guard dono.lowercased().contains("awikabot") else { continue }
    achadas += 1
    let processo = janela[kCGWindowOwnerPID as String] ?? "?"
    let limites = janela[kCGWindowBounds as String] ?? "?"
    let camada = janela[kCGWindowLayer as String] ?? "?"
    let titulo = janela[kCGWindowName as String] ?? "-"
    print("janela: dono \(dono); processo \(processo); camada \(camada); limites \(limites); titulo \(titulo)")
}
print("janelas do app na tela: \(achadas)")
