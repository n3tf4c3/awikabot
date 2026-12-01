// O menu do ícone do app na barra de menus, pela acessibilidade, como um leitor de tela o usaria:
//   swift menu.swift <pid> abrir                 abre o menu e o deixa aberto
//   swift menu.swift <pid> itens                 lista os itens, com a marca de cada um
//   swift menu.swift <pid> escolher "<título>"   escolhe o item (abre o menu, se preciso)
// No macOS 26 o ícone não é uma janela do app: quem o desenha é o sistema. A acessibilidade o
// acha pelo app, na barra dos extras dele.
import ApplicationServices
import Foundation

let argumentos = CommandLine.arguments
guard argumentos.count >= 3, let processo = pid_t(argumentos[1]) else {
    print("uso: menu.swift <pid> abrir | itens | escolher <título>")
    exit(2)
}

func valor(_ elemento: AXUIElement, _ atributo: String) -> CFTypeRef? {
    var resultado: CFTypeRef?
    return AXUIElementCopyAttributeValue(elemento, atributo as CFString, &resultado) == .success ? resultado : nil
}

func filhos(_ elemento: AXUIElement) -> [AXUIElement] {
    (valor(elemento, kAXChildrenAttribute as String) as? [AXUIElement]) ?? []
}

func titulo(_ elemento: AXUIElement) -> String {
    (valor(elemento, kAXTitleAttribute as String) as? String) ?? ""
}

let app = AXUIElementCreateApplication(processo)
guard let barra = valor(app, "AXExtrasMenuBar"), let icone = filhos(barra as! AXUIElement).first else {
    print("menu do icone: o app nao tem icone na barra de menus")
    exit(1)
}

/// Os itens do menu aberto, ou nenhum, com o menu fechado.
func itensAbertos() -> [AXUIElement] {
    filhos(icone).filter { (valor($0, kAXRoleAttribute as String) as? String) == "AXMenu" }.flatMap(filhos)
}

func abrir() -> [AXUIElement] {
    let abertos = itensAbertos()
    if !abertos.isEmpty { return abertos }
    AXUIElementPerformAction(icone, kAXPressAction as CFString)
    for _ in 0..<20 {
        usleep(100_000)
        let itens = itensAbertos()
        if !itens.isEmpty { return itens }
    }
    return []
}

switch argumentos[2] {
case "abrir":
    print("menu do icone aberto: \(abrir().count) itens")
case "itens":
    for item in abrir() {
        let marca = (valor(item, "AXMenuItemMarkChar") as? String) ?? ""
        print("item: \(titulo(item).isEmpty ? "(separador)" : titulo(item))\(marca.isEmpty ? "" : " [marcado]")")
    }
case "escolher":
    let desejado = argumentos.count > 3 ? argumentos[3] : ""
    guard let item = abrir().first(where: { titulo($0) == desejado }) else {
        print("menu do icone: nao ha o item \(desejado)")
        exit(1)
    }
    let resultado = AXUIElementPerformAction(item, kAXPressAction as CFString)
    print("escolhido: \(desejado) (\(resultado == .success ? "ok" : "erro \(resultado.rawValue)"))")
default:
    print("acao desconhecida: \(argumentos[2])")
    exit(2)
}
