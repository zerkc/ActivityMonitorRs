// Draws the ActivityMonitorRs app icon with CoreGraphics.
//
// One drawing function (`drawIcon`) renders every size directly, so the small sizes are drawn
// for their pixel grid and are not scaled down from the 1024 px master.
//
// Usage (from the repository root):
//   swift assets/icon/make_icon.swift /tmp/AppIcon.iconset assets/icon/icon-512.png
//   iconutil -c icns /tmp/AppIcon.iconset -o assets/icon/AppIcon.icns
//
// The first argument is the .iconset folder to write; the second is the 512 px PNG for the README.

import CoreGraphics
import Foundation
import ImageIO

/// The drawing is specified in a 1024 unit square, y down. Sizes below 64 px drop the pulse line,
/// which turns into noise at that scale.
let unit: CGFloat = 1024

func hex(_ value: UInt32, alpha: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat((value >> 16) & 0xff) / 255,
        green: CGFloat((value >> 8) & 0xff) / 255,
        blue: CGFloat(value & 0xff) / 255,
        alpha: alpha
    )
}

func drawIcon(in ctx: CGContext, pixels: Int) {
    let px = CGFloat(pixels)
    // Scale for line widths and shadow parameters, which are not in unit space.
    let s = px / unit

    ctx.clear(CGRect(x: 0, y: 0, width: px, height: px))
    // Unit space, y down: (0, 0) is the top left corner.
    ctx.translateBy(x: 0, y: px)
    ctx.scaleBy(x: s, y: -s)

    // The macOS icon grid: a 824 unit rounded square centred on the 1024 canvas.
    let tile = CGRect(x: 100, y: 100, width: 824, height: 824)
    let corner: CGFloat = 185
    let tilePath = CGPath(roundedRect: tile, cornerWidth: corner, cornerHeight: corner, transform: nil)

    // Soft shadow under the tile. Shadow offset and blur are in device pixels.
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -14 * s), blur: 30 * s, color: hex(0x000000, alpha: 0.42))
    ctx.addPath(tilePath)
    ctx.setFillColor(hex(0x1a2236))
    ctx.fillPath()
    ctx.restoreGState()

    // Dark blue-graphite vertical gradient, clipped to the tile.
    ctx.saveGState()
    ctx.addPath(tilePath)
    ctx.clip()
    let gradient = CGGradient(
        colorsSpace: CGColorSpaceCreateDeviceRGB(),
        colors: [hex(0x26324A), hex(0x0F1522)] as CFArray,
        locations: [0, 1]
    )!
    ctx.drawLinearGradient(
        gradient,
        start: CGPoint(x: 512, y: tile.minY),
        end: CGPoint(x: 512, y: tile.maxY),
        options: []
    )
    // A faint inner edge, so the tile keeps its shape on light backgrounds.
    let inner = CGPath(
        roundedRect: tile.insetBy(dx: 3, dy: 3),
        cornerWidth: corner - 3,
        cornerHeight: corner - 3,
        transform: nil
    )
    ctx.addPath(inner)
    ctx.setStrokeColor(hex(0xffffff, alpha: 0.10))
    ctx.setLineWidth(6)
    ctx.strokePath()
    ctx.restoreGState()

    // Four bars with rising and falling heights, in the monitor's resource colours
    // (`crates/app/src/theme.rs`): CPU, memory, network, GPU.
    let barColors: [UInt32] = [0x4cc2ff, 0xb07cf0, 0xe0a040, 0x2ec4b6]
    let barHeights: [CGFloat] = [290, 430, 240, 360]
    // At 16 and 32 px a 92 unit bar is about 1.5 px wide, so the bars get wider and closer.
    let small = pixels <= 32
    let barWidth: CGFloat = small ? 116 : 92
    let gap: CGFloat = small ? 38 : 46
    let baseline: CGFloat = 760
    let totalWidth = CGFloat(barColors.count) * barWidth + CGFloat(barColors.count - 1) * gap
    var x = (unit - totalWidth) / 2
    for (color, height) in zip(barColors, barHeights) {
        let rect = CGRect(x: x, y: baseline - height, width: barWidth, height: height)
        ctx.addPath(CGPath(roundedRect: rect, cornerWidth: 28, cornerHeight: 28, transform: nil))
        ctx.setFillColor(hex(color))
        ctx.fillPath()
        x += barWidth + gap
    }

    // One light pulse line crossing in front of the bars.
    if pixels >= 64 {
        let pulse = CGMutablePath()
        pulse.move(to: CGPoint(x: 176, y: 600))
        pulse.addLine(to: CGPoint(x: 330, y: 600))
        pulse.addLine(to: CGPoint(x: 378, y: 512))
        pulse.addLine(to: CGPoint(x: 432, y: 700))
        pulse.addLine(to: CGPoint(x: 500, y: 360))
        pulse.addLine(to: CGPoint(x: 566, y: 640))
        pulse.addLine(to: CGPoint(x: 624, y: 600))
        pulse.addLine(to: CGPoint(x: 848, y: 600))
        ctx.saveGState()
        ctx.setShadow(offset: .zero, blur: 16 * s, color: hex(0x8fd3ff, alpha: 0.55))
        ctx.addPath(pulse)
        ctx.setStrokeColor(hex(0xeef6ff, alpha: 0.96))
        ctx.setLineWidth(30)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)
        ctx.strokePath()
        ctx.restoreGState()
    }
}

func render(_ pixels: Int) -> CGImage {
    let space = CGColorSpace(name: CGColorSpace.sRGB)!
    guard let ctx = CGContext(
        data: nil,
        width: pixels,
        height: pixels,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: space,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else {
        fatalError("cannot create a \(pixels) px context")
    }
    drawIcon(in: ctx, pixels: pixels)
    guard let image = ctx.makeImage() else {
        fatalError("cannot make a \(pixels) px image")
    }
    return image
}

func writePNG(_ image: CGImage, to url: URL) {
    guard let destination = CGImageDestinationCreateWithURL(url as CFURL, "public.png" as CFString, 1, nil) else {
        fatalError("cannot create \(url.path)")
    }
    CGImageDestinationAddImage(destination, image, nil)
    guard CGImageDestinationFinalize(destination) else {
        fatalError("cannot write \(url.path)")
    }
}

let arguments = CommandLine.arguments
guard arguments.count == 3 else {
    print("usage: swift make_icon.swift <out.iconset> <icon-512.png>")
    exit(2)
}
let iconset = URL(fileURLWithPath: arguments[1], isDirectory: true)
let readme = URL(fileURLWithPath: arguments[2])
try FileManager.default.createDirectory(at: iconset, withIntermediateDirectories: true)

let entries: [(String, Int)] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]
for (name, pixels) in entries {
    writePNG(render(pixels), to: iconset.appendingPathComponent(name))
}
writePNG(render(512), to: readme)
print("wrote \(entries.count) sizes to \(iconset.path) and \(readme.path)")
