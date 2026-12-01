// O que o macOS deixa este processo fazer: mandar eventos (acessibilidade) e capturar a tela.
// Só consulta: nenhuma das duas chamadas abre pedido de permissão.
import ApplicationServices
import CoreGraphics

print("acessibilidade: \(AXIsProcessTrusted())")
print("gravacao de tela: \(CGPreflightScreenCaptureAccess())")
