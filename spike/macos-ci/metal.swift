// A máquina tem um dispositivo Metal? A GPUI desenha com ele.
import Metal

if let dispositivo = MTLCreateSystemDefaultDevice() {
    print("metal: \(dispositivo.name)")
} else {
    print("metal: nenhum dispositivo")
}
