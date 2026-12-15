// The app icon: a full sunburst of twelve white rays on a technicolour background. The rays are the
// half-burst mark mirrored top to bottom, so they sit 30° apart, offset 15° from the axes.
// Rebuild app/macos/icon.icns: scripts/build-icon.sh
import AppKit
import CoreGraphics

func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255, alpha: a)
}

let size = 1024
let space = CGColorSpace(name: CGColorSpace.sRGB)!
let ctx = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
let body = CGRect(x: 100, y: 100, width: 824, height: 824) // the macOS icon grid
let shape = CGPath(roundedRect: body, cornerWidth: 185, cornerHeight: 185, transform: nil)
let centre = CGPoint(x: 512, y: 512)

// drop shadow under the tile
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -10), blur: 28, color: rgb(0x000000, 0.3))
ctx.addPath(shape); ctx.setFillColor(rgb(0x000000)); ctx.fillPath()
ctx.restoreGState()

ctx.saveGState()
ctx.addPath(shape); ctx.clip()
// technicolour: a conic sweep through the spectrum...
let sweep: [UInt32] = [0xff3d7f, 0xff8a00, 0xffd400, 0x3ddc84, 0x00c2ff, 0x5b5bff, 0xb44dff, 0xff3d7f]
// CoreGraphics has no conic gradient, so the sweep is drawn as thin wedges
func channel(_ hex: UInt32, _ shift: UInt32) -> CGFloat { CGFloat((hex >> shift) & 0xff) / 255 }
let steps = 1440
ctx.setShouldAntialias(false) // no hairline seams between wedges
for i in 0..<steps {
    let f = CGFloat(i) / CGFloat(steps) * CGFloat(sweep.count - 1)
    let (a, b, t) = (sweep[Int(f)], sweep[min(Int(f) + 1, sweep.count - 1)], f - floor(f))
    let mix = { (s: UInt32) in channel(a, s) * (1 - t) + channel(b, s) * t }
    ctx.setFillColor(CGColor(srgbRed: mix(16), green: mix(8), blue: mix(0), alpha: 1))
    let from = CGFloat(i) / CGFloat(steps) * 2 * .pi + .pi / 3
    let to = CGFloat(i + 1) / CGFloat(steps) * 2 * .pi + .pi / 3 + 0.002
    ctx.move(to: centre)
    ctx.addArc(center: centre, radius: 800, startAngle: from, endAngle: to, clockwise: false)
    ctx.closePath(); ctx.fillPath()
}
// ...softened towards the middle so the rays read, and deepened at the edges
let glow = CGGradient(colorsSpace: space, colors: [rgb(0xffffff, 0.35), rgb(0xffffff, 0.0)] as CFArray, locations: [0, 1])!
ctx.setShouldAntialias(true)
ctx.drawRadialGradient(glow, startCenter: centre, startRadius: 0, endCenter: centre, endRadius: 300, options: [])
let vignette = CGGradient(colorsSpace: space, colors: [rgb(0x000000, 0.0), rgb(0x1a0033, 0.35)] as CFArray, locations: [0, 1])!
ctx.drawRadialGradient(vignette, startCenter: centre, startRadius: 300, endCenter: centre, endRadius: 600, options: [])
ctx.restoreGState()

// the rays: square-ended bars from an inner to an outer radius
let inner: CGFloat = 128, outer: CGFloat = 352, width: CGFloat = 60
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -4), blur: 14, color: rgb(0x2a0040, 0.35))
ctx.setFillColor(rgb(0xffffff))
ctx.beginTransparencyLayer(auxiliaryInfo: nil) // one shadow for all twelve
for k in 0..<12 {
    var t = CGAffineTransform(translationX: centre.x, y: centre.y).rotated(by: (15 + 30 * CGFloat(k)) * .pi / 180)
    ctx.addPath(CGPath(rect: CGRect(x: inner, y: -width / 2, width: outer - inner, height: width), transform: &t))
}
ctx.fillPath()
ctx.endTransparencyLayer()
ctx.restoreGState()

let image = ctx.makeImage()!
try! NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])!
    .write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
