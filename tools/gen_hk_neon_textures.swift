import AppKit
import CoreGraphics
import CoreText
import Foundation

struct SignSpec {
    let dir: String
    let width: Int
    let height: Int
    let bg: (CGFloat, CGFloat, CGFloat)
    let border: (CGFloat, CGFloat, CGFloat)
    let glow: (CGFloat, CGFloat, CGFloat)
    let mainText: String
    let subText: String
    let vertical: Bool
}

func makeContext(w: Int, h: Int) -> CGContext {
    let cs = CGColorSpaceCreateDeviceRGB()
    let ctx = CGContext(
        data: nil,
        width: w,
        height: h,
        bitsPerComponent: 8,
        bytesPerRow: w * 4,
        space: cs,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!
    return ctx
}

func savePNG(_ ctx: CGContext, to path: String) {
    let img = ctx.makeImage()!
    let rep = NSBitmapImageRep(cgImage: img)
    let data = rep.representation(using: .png, properties: [:])!
    try! data.write(to: URL(fileURLWithPath: path))
}

func saveFlatPBR(dir: String, w: Int, h: Int, rough: UInt8, metallic: UInt8) {
    let nrm = makeContext(w: 4, h: 4)
    nrm.setFillColor(red: 0.5, green: 0.5, blue: 1.0, alpha: 1.0)
    nrm.fill(CGRect(x: 0, y: 0, width: 4, height: 4))
    savePNG(nrm, to: "\(dir)/normal.png")

    let arm = makeContext(w: 4, h: 4)
    arm.setFillColor(red: 1.0, green: CGFloat(rough) / 255.0, blue: CGFloat(metallic) / 255.0, alpha: 1.0)
    arm.fill(CGRect(x: 0, y: 0, width: 4, height: 4))
    savePNG(arm, to: "\(dir)/rough.png")
}

func drawText(_ ctx: CGContext, text: String, fontName: String, size: CGFloat, color: CGColor, glowColor: CGColor?, rect: CGRect, vertical: Bool) {
    ctx.saveGState()
    if let g = glowColor {
        ctx.setShadow(offset: .zero, blur: size * 0.24, color: g)
    }
    let font = CTFontCreateWithName(fontName as CFString, size, nil)
    let para = NSMutableParagraphStyle()
    para.alignment = .center
    let attrs: [NSAttributedString.Key: Any] = [
        .font: font,
        .foregroundColor: NSColor(cgColor: color) ?? NSColor.white,
        .paragraphStyle: para,
    ]
    let ns = NSGraphicsContext(cgContext: ctx, flipped: false)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = ns
    if vertical {
        let chars = Array(text)
        let step = rect.height / CGFloat(max(chars.count, 1))
        for (idx, ch) in chars.enumerated() {
            let s = String(ch) as NSString
            let y = rect.maxY - step * (CGFloat(idx) + 0.85)
            let cr = CGRect(x: rect.minX, y: y, width: rect.width, height: step)
            s.draw(in: cr, withAttributes: attrs)
        }
    } else {
        (text as NSString).draw(in: rect, withAttributes: attrs)
    }
    NSGraphicsContext.restoreGraphicsState()
    ctx.restoreGState()
}

func generateSign(_ spec: SignSpec) {
    let fm = FileManager.default
    try! fm.createDirectory(atPath: spec.dir, withIntermediateDirectories: true)
    let w = spec.width
    let h = spec.height
    let ctx = makeContext(w: w, h: h)

    // Dark glossy sign backing
    ctx.setFillColor(red: spec.bg.0, green: spec.bg.1, blue: spec.bg.2, alpha: 1.0)
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))

    // Subtle scanline / acrylic texture
    ctx.setFillColor(red: 1, green: 1, blue: 1, alpha: 0.04)
    for y in stride(from: 0, to: h, by: 6) {
        ctx.fill(CGRect(x: 0, y: y, width: w, height: 2))
    }

    // Glowing neon tube frame
    let borderCol = CGColor(red: spec.border.0, green: spec.border.1, blue: spec.border.2, alpha: 1.0)
    let glowCol = CGColor(red: spec.glow.0, green: spec.glow.1, blue: spec.glow.2, alpha: 0.95)
    ctx.saveGState()
    ctx.setShadow(offset: .zero, blur: 18, color: glowCol)
    ctx.setStrokeColor(borderCol)
    ctx.setLineWidth(10)
    ctx.stroke(CGRect(x: 16, y: 16, width: w - 32, height: h - 32))
    ctx.restoreGState()

    // Inner accent line
    ctx.setStrokeColor(red: 1, green: 1, blue: 1, alpha: 0.55)
    ctx.setLineWidth(2)
    ctx.stroke(CGRect(x: 28, y: 28, width: w - 56, height: h - 56))

    let mainCol = CGColor(red: 0.98, green: 0.99, blue: 1.0, alpha: 1.0)
    let subCol = borderCol

    if spec.vertical {
        let count = max(spec.mainText.count, 1)
        let mainSize = min(CGFloat(w) * 0.62, CGFloat(h - 90) / CGFloat(count) * 0.78)
        drawText(
            ctx,
            text: spec.mainText,
            fontName: "PingFangTC-Semibold",
            size: mainSize,
            color: mainCol,
            glowColor: glowCol,
            rect: CGRect(x: 24, y: 58, width: w - 48, height: h - 96),
            vertical: true
        )
        drawText(
            ctx,
            text: spec.subText,
            fontName: "HelveticaNeue-Bold",
            size: 24,
            color: subCol,
            glowColor: glowCol,
            rect: CGRect(x: 20, y: 24, width: w - 40, height: 34),
            vertical: false
        )
    } else {
        drawText(
            ctx,
            text: spec.mainText,
            fontName: "PingFangTC-Semibold",
            size: CGFloat(h) * 0.34,
            color: mainCol,
            glowColor: glowCol,
            rect: CGRect(x: 28, y: CGFloat(h) * 0.34, width: CGFloat(w - 56), height: CGFloat(h) * 0.44),
            vertical: false
        )
        drawText(
            ctx,
            text: spec.subText,
            fontName: "HelveticaNeue-Bold",
            size: CGFloat(h) * 0.14,
            color: subCol,
            glowColor: glowCol,
            rect: CGRect(x: 28, y: 34, width: CGFloat(w - 56), height: CGFloat(h) * 0.22),
            vertical: false
        )
    }

    savePNG(ctx, to: "\(spec.dir)/albedo.png")
    saveFlatPBR(dir: spec.dir, w: w, h: h, rough: 45, metallic: 25)
    print("Generated \(spec.dir)")
}

func generateTransparentNeon(dir: String, w: Int, h: Int, parts: [(String, (CGFloat, CGFloat, CGFloat), (CGFloat, CGFloat, CGFloat), CGRect, CGFloat)]) {
    try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    let ctx = makeContext(w: w, h: h)
    ctx.clear(CGRect(x: 0, y: 0, width: w, height: h))

    // Thin dark steel horizontal mounting rails (alpha=1) so neon tubes float authentically on trusses
    ctx.setFillColor(red: 0.07, green: 0.08, blue: 0.09, alpha: 1.0)
    ctx.fill(CGRect(x: 8, y: CGFloat(h) * 0.28, width: CGFloat(w - 16), height: 8))
    ctx.fill(CGRect(x: 8, y: CGFloat(h) * 0.68, width: CGFloat(w - 16), height: 8))

    for (text, col, glow, rect, fsize) in parts {
        let c = CGColor(red: col.0, green: col.1, blue: col.2, alpha: 1.0)
        let g = CGColor(red: glow.0, green: glow.1, blue: glow.2, alpha: 1.0)
        // Double-pass neon tube glow + bright white-hot core
        drawText(ctx, text: text, fontName: "PingFangTC-Semibold", size: fsize, color: g, glowColor: g, rect: rect, vertical: false)
        drawText(ctx, text: text, fontName: "PingFangTC-Semibold", size: fsize, color: c, glowColor: g, rect: rect, vertical: false)
    }
    savePNG(ctx, to: "\(dir)/albedo.png")
    saveFlatPBR(dir: dir, w: 4, h: 4, rough: 30, metallic: 10)
    print("Generated cutout neon \(dir)")
}

func generateRoad() {
    let dir = "assets/textures/hk_road"
    try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    let w = 512, h = 1024

    // Build smooth continuous per-pixel organic wet puddles + aggregate noise (NO hard ellipse borders!)
    var albBytes = [UInt8](repeating: 255, count: w * h * 4)
    var rghBytes = [UInt8](repeating: 255, count: w * h * 4)
    var seed: UInt64 = 0x12345678
    for y in 0..<h {
        let fy = Double(y) / Double(h) * Double.pi * 2.0
        for x in 0..<w {
            let fx = Double(x) / Double(w) * Double.pi * 2.0
            seed = seed &* 6364136223846793005 &+ 1
            let grain = Double((seed >> 48) & 0xFF) / 255.0

            // Multi-frequency continuous puddle field (0 = mirror-wet puddle, 1 = damp/dry asphalt)
            let n1 = sin(fx * 2.0 + sin(fy * 1.0)) * cos(fy * 2.0 + cos(fx * 2.0))
            let n2 = sin(fx * 5.0 - fy * 3.0) * 0.45 + cos(fx * 3.0 + fy * 7.0) * 0.35
            let field = (n1 * 0.65 + n2 * 0.35) * 0.5 + 0.5
            // Tire tracks near lane centers dampen roughness variation slightly
            let puddle = max(0.0, min(1.0, (field - 0.34) / 0.34))

            let baseV = (15.0 + puddle * 14.0 + grain * 10.0)
            let idx = (y * w + x) * 4
            albBytes[idx]     = UInt8(min(255.0, baseV * 0.94))
            albBytes[idx + 1] = UInt8(min(255.0, baseV * 1.00))
            albBytes[idx + 2] = UInt8(min(255.0, baseV * 1.12))
            albBytes[idx + 3] = 255

            // Mirror puddles = 10/255 (~0.04 rough), damp = 75..120/255
            let roughVal = 10.0 + pow(puddle, 1.35) * 108.0 + grain * 14.0
            let metVal = (1.0 - puddle) * 35.0
            rghBytes[idx]     = 255
            rghBytes[idx + 1] = UInt8(min(240.0, max(8.0, roughVal)))
            rghBytes[idx + 2] = UInt8(min(80.0, metVal))
            rghBytes[idx + 3] = 255
        }
    }

    let cs = CGColorSpaceCreateDeviceRGB()
    let actx = CGContext(data: &albBytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    // Subtle crisp double white curb lines + center dashed line
    actx.setFillColor(red: 0.78, green: 0.82, blue: 0.88, alpha: 0.88)
    actx.fill(CGRect(x: 16, y: 0, width: 8, height: h))
    actx.fill(CGRect(x: 28, y: 0, width: 4, height: h))
    actx.fill(CGRect(x: w - 24, y: 0, width: 8, height: h))
    actx.fill(CGRect(x: w - 32, y: 0, width: 4, height: h))
    for y in stride(from: 28, to: h, by: 128) {
        actx.fill(CGRect(x: w / 2 - 4, y: y, width: 7, height: 64))
    }
    // Painted "80" stencil
    actx.setStrokeColor(red: 0.78, green: 0.66, blue: 0.22, alpha: 0.72)
    actx.setLineWidth(5)
    actx.stroke(CGRect(x: 78, y: 260, width: 124, height: 150))
    drawText(actx, text: "80", fontName: "HelveticaNeue-CondensedBold", size: 84, color: CGColor(red: 0.84, green: 0.86, blue: 0.90, alpha: 0.78), glowColor: nil, rect: CGRect(x: 82, y: 284, width: 116, height: 105), vertical: false)
    savePNG(actx, to: "\(dir)/albedo.png")

    let rctx = CGContext(data: &rghBytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    savePNG(rctx, to: "\(dir)/rough.png")

    // Micro-bump asphalt normal map (flat mirror in deep puddles, fine stone shimmer on damp asphalt)
    var nrmBytes = [UInt8](repeating: 255, count: w * h * 4)
    var nseed: UInt64 = 0xCAFE1234
    for y in 0..<h {
        let fy = Double(y) / Double(h) * Double.pi * 2.0
        for x in 0..<w {
            let fx = Double(x) / Double(w) * Double.pi * 2.0
            nseed = nseed &* 6364136223846793005 &+ 1
            let n1 = sin(fx * 2.0 + sin(fy * 1.0)) * cos(fy * 2.0 + cos(fx * 2.0))
            let n2 = sin(fx * 5.0 - fy * 3.0) * 0.45 + cos(fx * 3.0 + fy * 7.0) * 0.35
            let field = (n1 * 0.65 + n2 * 0.35) * 0.5 + 0.5
            let puddle = max(0.0, min(1.0, (field - 0.34) / 0.34))
            let jx = (Double((nseed >> 40) & 0xFF) / 255.0 - 0.5) * 26.0 * puddle
            let jy = (Double((nseed >> 48) & 0xFF) / 255.0 - 0.5) * 26.0 * puddle
            let idx = (y * w + x) * 4
            nrmBytes[idx]     = UInt8(max(96.0, min(160.0, 128.0 + jx)))
            nrmBytes[idx + 1] = UInt8(max(96.0, min(160.0, 128.0 + jy)))
            nrmBytes[idx + 2] = 248
            nrmBytes[idx + 3] = 255
        }
    }
    let nctx = CGContext(data: &nrmBytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    savePNG(nctx, to: "\(dir)/normal.png")
    print("Generated organic wet \(dir)")
}

func generateCrosswalk() {
    let dir = "assets/textures/hk_crosswalk"
    try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    let w = 512, h = 256
    let ctx = makeContext(w: w, h: h)
    ctx.setFillColor(red: 0.08, green: 0.09, blue: 0.11, alpha: 1.0)
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))

    // Bold amber-yellow zebra stripes matching Target Image 3
    for ix in stride(from: 18, to: w - 18, by: 46) {
        ctx.setFillColor(red: 0.98, green: 0.72, blue: 0.12, alpha: 1.0)
        ctx.fill(CGRect(x: ix, y: 22, width: 24, height: h - 44))
    }
    savePNG(ctx, to: "\(dir)/albedo.png")
    saveFlatPBR(dir: dir, w: 4, h: 4, rough: 42, metallic: 15)
    print("Generated \(dir)")
}

func saveNormalFromHeight(dir: String, w: Int, h: Int, height: [Double], strength: Double) {
    var nrmBytes = [UInt8](repeating: 255, count: w * h * 4)
    for y in 0..<h {
        let ym = (y + h - 1) % h
        let yp = (y + 1) % h
        for x in 0..<w {
            let xm = (x + w - 1) % w
            let xp = (x + 1) % w
            let dx = (height[y * w + xp] - height[y * w + xm]) * strength
            let dy = (height[yp * w + x] - height[ym * w + x]) * strength
            var nx = -dx
            var ny = -dy
            var nz = 1.0
            let len = sqrt(nx * nx + ny * ny + nz * nz)
            nx /= len; ny /= len; nz /= len
            let idx = (y * w + x) * 4
            nrmBytes[idx]     = UInt8(max(0.0, min(255.0, (nx * 0.5 + 0.5) * 255.0)))
            nrmBytes[idx + 1] = UInt8(max(0.0, min(255.0, (ny * 0.5 + 0.5) * 255.0)))
            nrmBytes[idx + 2] = UInt8(max(0.0, min(255.0, (nz * 0.5 + 0.5) * 255.0)))
            nrmBytes[idx + 3] = 255
        }
    }
    let cs = CGColorSpaceCreateDeviceRGB()
    let ctx = CGContext(data: &nrmBytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    savePNG(ctx, to: "\(dir)/normal.png")
}

func saveArmFromArrays(dir: String, w: Int, h: Int, rough: [Double], metal: [Double]) {
    var bytes = [UInt8](repeating: 255, count: w * h * 4)
    for i in 0..<(w * h) {
        let idx = i * 4
        bytes[idx]     = 235
        bytes[idx + 1] = UInt8(max(10.0, min(245.0, rough[i] * 255.0)))
        bytes[idx + 2] = UInt8(max(0.0, min(245.0, metal[i] * 255.0)))
        bytes[idx + 3] = 255
    }
    let cs = CGColorSpaceCreateDeviceRGB()
    let ctx = CGContext(data: &bytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    savePNG(ctx, to: "\(dir)/rough.png")
}

func generateMegablockFacade() {
    let dir = "assets/textures/hk_megablock_facade"
    try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    let w = 512, h = 512
    let ctx = makeContext(w: w, h: h)
    var heightMap = [Double](repeating: 0.72, count: w * h)
    var roughMap = [Double](repeating: 0.72, count: w * h)
    var metalMap = [Double](repeating: 0.14, count: w * h)

    ctx.setFillColor(red: 0.16, green: 0.17, blue: 0.19, alpha: 1.0)
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))

    // Concrete horizontal slab beams + rust drip streaks underneath
    var seed: UInt64 = 0xBEEF4242
    for row in 0..<8 {
        let y0 = row * 64
        ctx.setFillColor(red: 0.25, green: 0.26, blue: 0.27, alpha: 1.0)
        ctx.fill(CGRect(x: 0, y: y0, width: w, height: 14))
        for y in y0..<min(h, y0 + 14) {
            for x in 0..<w { heightMap[y * w + x] = 0.92 }
        }
        // Subtle rust drip stains under concrete ledges
        for x in stride(from: 8, to: w, by: 22) {
            seed = seed &* 6364136223846793005 &+ 1
            if (seed >> 44) % 3 == 0 {
                let dlen = Int(10 + ((seed >> 36) % 24))
                ctx.setFillColor(red: 0.34, green: 0.16, blue: 0.08, alpha: 0.38)
                ctx.fill(CGRect(x: x, y: y0 + 12, width: 4, height: dlen))
            }
        }
        let wy = y0 + 20
        for col in 0..<8 {
            let wx = col * 64 + 6
            seed = seed &* 6364136223846793005 &+ 1
            let m = (seed >> 40) % 9
            if m == 0 {
                ctx.setFillColor(red: 0.92, green: 0.56, blue: 0.22, alpha: 1.0)
            } else if m == 1 {
                ctx.setFillColor(red: 0.20, green: 0.62, blue: 0.72, alpha: 1.0)
            } else {
                ctx.setFillColor(red: 0.06, green: 0.11, blue: 0.15, alpha: 1.0)
            }
            ctx.fill(CGRect(x: wx, y: wy, width: 52, height: 34))
            ctx.setFillColor(red: 0.11, green: 0.12, blue: 0.13, alpha: 1.0)
            ctx.fill(CGRect(x: wx + 25, y: wy, width: 3, height: 34))
            for y in wy..<min(h, wy + 34) {
                for x in wx..<min(w, wx + 52) {
                    let is_mul = (x >= wx + 25 && x < wx + 28)
                    heightMap[y * w + x] = is_mul ? 0.55 : 0.18
                    roughMap[y * w + x] = is_mul ? 0.50 : 0.14
                    metalMap[y * w + x] = is_mul ? 0.65 : 0.25
                }
            }
        }
    }
    savePNG(ctx, to: "\(dir)/albedo.png")
    saveNormalFromHeight(dir: dir, w: w, h: h, height: heightMap, strength: 3.4)
    saveArmFromArrays(dir: dir, w: w, h: h, rough: roughMap, metal: metalMap)
    print("Generated bumped \(dir)")
}

func generateMegablockRust() {
    let dir = "assets/textures/hk_megablock_rust"
    try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    let w = 512, h = 512
    let ctx = makeContext(w: w, h: h)
    var heightMap = [Double](repeating: 0.6, count: w * h)
    var roughMap = [Double](repeating: 0.65, count: w * h)
    var metalMap = [Double](repeating: 0.55, count: w * h)

    // Oxidized teal-slate corrugated industrial panels with rusted rivets & vent louvers
    ctx.setFillColor(red: 0.14, green: 0.19, blue: 0.20, alpha: 1.0)
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))

    var seed: UInt64 = 0x5150ABCD
    for y in stride(from: 0, to: h, by: 16) {
        let dark = (y / 16) % 2 == 0
        ctx.setFillColor(red: dark ? 0.12 : 0.18, green: dark ? 0.17 : 0.23, blue: dark ? 0.18 : 0.24, alpha: 1.0)
        ctx.fill(CGRect(x: 0, y: y, width: w, height: 14))
        for yy in y..<min(h, y + 14) {
            for x in 0..<w { heightMap[yy * w + x] = dark ? 0.45 : 0.78 }
        }
    }
    // Rust patches & grime streaks
    for _ in 0..<42 {
        seed = seed &* 6364136223846793005 &+ 1
        let rx = CGFloat((seed >> 16) % UInt64(w))
        let ry = CGFloat((seed >> 28) % UInt64(h))
        let rw = CGFloat(14 + (seed >> 40) % 44)
        let rh = CGFloat(24 + (seed >> 48) % 80)
        ctx.setFillColor(red: 0.36, green: 0.17, blue: 0.08, alpha: 0.46)
        ctx.fill(CGRect(x: rx, y: ry, width: rw, height: rh))
    }
    // Lit & dark louvered vents
    for row in 0..<4 {
        for col in 0..<4 {
            let vx = col * 128 + 20, vy = row * 128 + 30
            seed = seed &* 6364136223846793005 &+ 1
            let glow = (seed >> 40) % 5 == 0
            ctx.setFillColor(red: glow ? 0.85 : 0.06, green: glow ? 0.52 : 0.09, blue: glow ? 0.20 : 0.11, alpha: 1.0)
            ctx.fill(CGRect(x: vx, y: vy, width: 88, height: 58))
            for ly in stride(from: vy + 6, to: vy + 56, by: 10) {
                ctx.setFillColor(red: 0.08, green: 0.09, blue: 0.10, alpha: 0.9)
                ctx.fill(CGRect(x: vx, y: ly, width: 88, height: 3))
            }
            for y in vy..<min(h, vy + 58) {
                for x in vx..<min(w, vx + 88) {
                    heightMap[y * w + x] = ((y - vy) % 10 < 3) ? 0.85 : 0.20
                    roughMap[y * w + x] = glow ? 0.22 : 0.45
                }
            }
        }
    }
    savePNG(ctx, to: "\(dir)/albedo.png")
    saveNormalFromHeight(dir: dir, w: w, h: h, height: heightMap, strength: 3.6)
    saveArmFromArrays(dir: dir, w: w, h: h, rough: roughMap, metal: metalMap)
    print("Generated bumped \(dir)")
}

func generateMegablockGlass() {
    let dir = "assets/textures/hk_megablock_glass"
    try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    let w = 512, h = 512
    let ctx = makeContext(w: w, h: h)
    var heightMap = [Double](repeating: 0.25, count: w * h)
    var roughMap = [Double](repeating: 0.16, count: w * h)
    var metalMap = [Double](repeating: 0.70, count: w * h)

    ctx.setFillColor(red: 0.06, green: 0.11, blue: 0.16, alpha: 1.0)
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))

    var seed: UInt64 = 0x77AA1122
    for row in 0..<8 {
        for col in 0..<8 {
            let x = col * 64 + 4, y = row * 64 + 4
            seed = seed &* 6364136223846793005 &+ 1
            let m = (seed >> 40) % 10
            if m <= 1 {
                ctx.setFillColor(red: 0.18, green: 0.62, blue: 0.78, alpha: 1.0)
            } else if m == 2 {
                ctx.setFillColor(red: 0.84, green: 0.58, blue: 0.24, alpha: 1.0)
            } else {
                ctx.setFillColor(red: 0.05, green: 0.12, blue: 0.18, alpha: 1.0)
            }
            ctx.fill(CGRect(x: x, y: y, width: 56, height: 56))
        }
    }
    // Crisp dark steel mullions raised in heightMap
    ctx.setFillColor(red: 0.11, green: 0.13, blue: 0.16, alpha: 1.0)
    for k in stride(from: 0, to: w, by: 64) {
        ctx.fill(CGRect(x: k, y: 0, width: 8, height: h))
        ctx.fill(CGRect(x: 0, y: k, width: w, height: 8))
        for y in 0..<h {
            for dx in 0..<8 {
                let xx = (k + dx) % w
                heightMap[y * w + xx] = 0.85
                roughMap[y * w + xx] = 0.38
            }
        }
        for dy in 0..<8 {
            let yy = (k + dy) % h
            for x in 0..<w {
                heightMap[yy * w + x] = 0.85
                roughMap[yy * w + x] = 0.38
            }
        }
    }
    savePNG(ctx, to: "\(dir)/albedo.png")
    saveNormalFromHeight(dir: dir, w: w, h: h, height: heightMap, strength: 3.2)
    saveArmFromArrays(dir: dir, w: w, h: h, rough: roughMap, metal: metalMap)
    print("Generated bumped \(dir)")
}

func generateDecalsAndStreetSigns() {
    // 1. Alpha-cutout rust drip & weathering decal
    let rdir = "assets/textures/hk_decal_rust"
    try! FileManager.default.createDirectory(atPath: rdir, withIntermediateDirectories: true)
    let w = 256, h = 256
    let rctx = makeContext(w: w, h: h)
    rctx.clear(CGRect(x: 0, y: 0, width: w, height: h))
    var seed: UInt64 = 0xD3CA1234
    for i in 0..<28 {
        seed = seed &* 6364136223846793005 &+ 1
        let sx = 12 + (i * 9) % (w - 28)
        let sh = 40 + Int((seed >> 32) % 180)
        let sw = 6 + Int((seed >> 44) % 14)
        rctx.setFillColor(red: 0.38, green: 0.15, blue: 0.06, alpha: 0.92)
        rctx.fill(CGRect(x: sx, y: h - sh, width: sw, height: sh))
        rctx.setFillColor(red: 0.22, green: 0.09, blue: 0.04, alpha: 0.95)
        rctx.fill(CGRect(x: sx + 2, y: h - sh / 2, width: max(2, sw - 4), height: sh / 2))
    }
    savePNG(rctx, to: "\(rdir)/albedo.png")
    saveFlatPBR(dir: rdir, w: 4, h: 4, rough: 215, metallic: 10)

    // 2. Alpha-cutout cyberpunk graffiti stencil decal
    let gdir = "assets/textures/hk_decal_graffiti"
    try! FileManager.default.createDirectory(atPath: gdir, withIntermediateDirectories: true)
    let gctx = makeContext(w: 512, h: 256)
    gctx.clear(CGRect(x: 0, y: 0, width: 512, height: 256))
    drawText(gctx, text: "九龍寨城", fontName: "PingFangTC-Semibold", size: 78,
             color: CGColor(red: 0.95, green: 0.22, blue: 0.42, alpha: 0.96),
             glowColor: CGColor(red: 0.95, green: 0.15, blue: 0.35, alpha: 0.7),
             rect: CGRect(x: 16, y: 110, width: 480, height: 110), vertical: false)
    drawText(gctx, text: "NO FUTURE // SECTOR-04", fontName: "HelveticaNeue-Bold", size: 32,
             color: CGColor(red: 0.18, green: 0.90, blue: 0.98, alpha: 0.96),
             glowColor: nil,
             rect: CGRect(x: 16, y: 34, width: 480, height: 60), vertical: false)
    savePNG(gctx, to: "\(gdir)/albedo.png")
    saveFlatPBR(dir: gdir, w: 4, h: 4, rough: 190, metallic: 5)

    // 3. Hong Kong Bilingual Street Plate: 彌敦道 NATHAN RD
    let sdir = "assets/textures/hk_street_nathan"
    try! FileManager.default.createDirectory(atPath: sdir, withIntermediateDirectories: true)
    let sctx = makeContext(w: 512, h: 192)
    sctx.setFillColor(red: 0.92, green: 0.93, blue: 0.90, alpha: 1.0)
    sctx.fill(CGRect(x: 0, y: 0, width: 512, height: 192))
    sctx.setStrokeColor(red: 0.08, green: 0.09, blue: 0.10, alpha: 1.0)
    sctx.setLineWidth(12)
    sctx.stroke(CGRect(x: 10, y: 10, width: 492, height: 172))
    let blk = CGColor(red: 0.06, green: 0.07, blue: 0.08, alpha: 1.0)
    drawText(sctx, text: "彌敦道", fontName: "PingFangTC-Semibold", size: 68, color: blk, glowColor: nil, rect: CGRect(x: 20, y: 80, width: 472, height: 86), vertical: false)
    drawText(sctx, text: "NATHAN ROAD  →  MONG KOK", fontName: "HelveticaNeue-Bold", size: 26, color: blk, glowColor: nil, rect: CGRect(x: 20, y: 26, width: 472, height: 42), vertical: false)
    savePNG(sctx, to: "\(sdir)/albedo.png")
    saveFlatPBR(dir: sdir, w: 4, h: 4, rough: 95, metallic: 20)

    // 4. Traffic / Speed Sign: 80 KM/H • 小心行人
    let wdir = "assets/textures/hk_street_warning"
    try! FileManager.default.createDirectory(atPath: wdir, withIntermediateDirectories: true)
    let wctx = makeContext(w: 256, h: 256)
    wctx.setFillColor(red: 0.96, green: 0.72, blue: 0.10, alpha: 1.0)
    wctx.fill(CGRect(x: 0, y: 0, width: 256, height: 256))
    wctx.setStrokeColor(red: 0.06, green: 0.06, blue: 0.06, alpha: 1.0)
    wctx.setLineWidth(12)
    wctx.stroke(CGRect(x: 12, y: 12, width: 232, height: 232))
    drawText(wctx, text: "80", fontName: "HelveticaNeue-CondensedBold", size: 110, color: blk, glowColor: nil, rect: CGRect(x: 16, y: 90, width: 224, height: 120), vertical: false)
    drawText(wctx, text: "小心行人 • SLOW", fontName: "PingFangTC-Semibold", size: 24, color: blk, glowColor: nil, rect: CGRect(x: 16, y: 28, width: 224, height: 46), vertical: false)
    savePNG(wctx, to: "\(wdir)/albedo.png")
    saveFlatPBR(dir: wdir, w: 4, h: 4, rough: 80, metallic: 25)

    // 5. Cast-iron Manhole Grate with real concentric embossed normal map
    let mdir = "assets/textures/hk_manhole"
    try! FileManager.default.createDirectory(atPath: mdir, withIntermediateDirectories: true)
    let msz = 256
    let mctx = makeContext(w: msz, h: msz)
    mctx.setFillColor(red: 0.16, green: 0.17, blue: 0.19, alpha: 1.0)
    mctx.fill(CGRect(x: 0, y: 0, width: msz, height: msz))
    var mh = [Double](repeating: 0.65, count: msz * msz)
    for y in 0..<msz {
        for x in 0..<msz {
            let dx = Double(x - 128) / 128.0
            let dy = Double(y - 128) / 128.0
            let r = sqrt(dx * dx + dy * dy)
            let ang = atan2(dy, dx)
            let ring = abs((r * 10.0).truncatingRemainder(dividingBy: 1.0) - 0.5) < 0.16
            let spoke = abs(sin(ang * 8.0)) < 0.22 && r > 0.2
            if r > 0.90 || ring || spoke {
                mh[y * msz + x] = 0.90
            } else {
                mh[y * msz + x] = 0.25
            }
        }
    }
    mctx.setStrokeColor(red: 0.28, green: 0.25, blue: 0.23, alpha: 1.0)
    mctx.setLineWidth(6)
    for rad in [40, 72, 102] {
        mctx.strokeEllipse(in: CGRect(x: 128 - rad, y: 128 - rad, width: rad * 2, height: rad * 2))
    }
    savePNG(mctx, to: "\(mdir)/albedo.png")
    saveNormalFromHeight(dir: mdir, w: msz, h: msz, height: mh, strength: 4.0)
    saveArmFromArrays(dir: mdir, w: msz, h: msz, rough: [Double](repeating: 0.42, count: msz * msz), metal: [Double](repeating: 0.82, count: msz * msz))
    print("Generated decals, street signs & manhole")
}

func generateCommercialBillboard(dir: String, bg1: (CGFloat, CGFloat, CGFloat), bg2: (CGFloat, CGFloat, CGFloat), title: String, sub: String, accent: (CGFloat, CGFloat, CGFloat)) {
    try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    let w = 512, h = 512
    let ctx = makeContext(w: w, h: h)
    ctx.setFillColor(red: bg1.0, green: bg1.1, blue: bg1.2, alpha: 1.0)
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
    ctx.setFillColor(red: bg2.0, green: bg2.1, blue: bg2.2, alpha: 0.85)
    ctx.fill(CGRect(x: 24, y: 150, width: w - 48, height: 220))
    ctx.setFillColor(red: accent.0, green: accent.1, blue: accent.2, alpha: 0.95)
    ctx.fillEllipse(in: CGRect(x: 136, y: 170, width: 240, height: 180))

    let tcol = CGColor(red: 1, green: 1, blue: 1, alpha: 1)
    let gcol = CGColor(red: accent.0, green: accent.1, blue: accent.2, alpha: 0.95)
    drawText(ctx, text: title, fontName: "PingFangTC-Semibold", size: 54, color: tcol, glowColor: gcol, rect: CGRect(x: 24, y: 380, width: w - 48, height: 90), vertical: false)
    drawText(ctx, text: sub, fontName: "HelveticaNeue-Bold", size: 32, color: tcol, glowColor: gcol, rect: CGRect(x: 24, y: 40, width: w - 48, height: 70), vertical: false)
    savePNG(ctx, to: "\(dir)/albedo.png")
    saveFlatPBR(dir: dir, w: 4, h: 4, rough: 35, metallic: 10)
    print("Generated \(dir)")
}

func generateTowerFacade() {
    let dir = "assets/textures/hk_tower_facade"
    try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    let w = 512, h = 512
    let ctx = makeContext(w: w, h: h)

    // Concrete structural frame
    ctx.setFillColor(red: 0.22, green: 0.24, blue: 0.27, alpha: 1.0)
    ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))

    // Curtain-wall glass bays + subtle interior warm/cool lights
    let cols = 8, rows = 8
    let cw = w / cols, rh = h / rows
    var seed: UInt64 = 0x9E3779B9
    for r in 0..<rows {
        for c in 0..<cols {
            seed = seed &* 6364136223846793005 &+ 1
            let lit = (seed >> 40) % 7
            if lit == 0 {
                ctx.setFillColor(red: 0.35, green: 0.62, blue: 0.72, alpha: 1.0)
            } else if lit == 1 {
                ctx.setFillColor(red: 0.68, green: 0.56, blue: 0.34, alpha: 1.0)
            } else {
                ctx.setFillColor(red: 0.10, green: 0.16, blue: 0.22, alpha: 1.0)
            }
            ctx.fill(CGRect(x: c * cw + 6, y: r * rh + 8, width: cw - 12, height: rh - 14))
        }
    }

    savePNG(ctx, to: "\(dir)/albedo.png")
    saveFlatPBR(dir: dir, w: w, h: h, rough: 64, metallic: 90)
    print("Generated \(dir)")
}

let signs: [SignSpec] = [
    SignSpec(dir: "assets/textures/hk_neon_kowloon", width: 512, height: 256,
             bg: (0.04, 0.06, 0.10), border: (0.05, 0.92, 0.98), glow: (0.0, 0.90, 1.0),
             mainText: "九龍冰室", subText: "KOWLOON CAFE • 24H", vertical: false),
    SignSpec(dir: "assets/textures/hk_neon_cyber", width: 256, height: 512,
             bg: (0.08, 0.03, 0.10), border: (1.0, 0.18, 0.62), glow: (1.0, 0.10, 0.55),
             mainText: "新世紀電器", subText: "ECHO CYBER", vertical: true),
    SignSpec(dir: "assets/textures/hk_neon_market", width: 512, height: 256,
             bg: (0.10, 0.03, 0.03), border: (1.0, 0.25, 0.15), glow: (1.0, 0.22, 0.10),
             mainText: "香港大排檔", subText: "KINJO NOODLES", vertical: false),
    SignSpec(dir: "assets/textures/hk_neon_pawn", width: 256, height: 512,
             bg: (0.03, 0.08, 0.06), border: (0.18, 1.0, 0.52), glow: (0.10, 1.0, 0.45),
             mainText: "銀龍大押", subText: "CIRRUS SL-03", vertical: true),
    SignSpec(dir: "assets/textures/hk_neon_tea", width: 512, height: 256,
             bg: (0.06, 0.05, 0.02), border: (1.0, 0.78, 0.16), glow: (1.0, 0.72, 0.10),
             mainText: "太平山茶樓", subText: "PEAK TEA HOUSE", vertical: false),
    SignSpec(dir: "assets/textures/hk_neon_clinic", width: 256, height: 512,
             bg: (0.04, 0.05, 0.12), border: (0.35, 0.65, 1.0), glow: (0.25, 0.58, 1.0),
             mainText: "賽博診所", subText: "CYBERMED 09", vertical: true),
    SignSpec(dir: "assets/textures/hk_sign_vivarium", width: 1024, height: 256,
             bg: (0.04, 0.05, 0.06), border: (0.95, 0.88, 0.72), glow: (1.0, 0.88, 0.65),
             mainText: "V I V A R I U M", subText: "生態天穹 • SECTOR 04 SKY-DOME", vertical: false),
    SignSpec(dir: "assets/textures/hk_sign_synapse", width: 512, height: 256,
             bg: (0.08, 0.03, 0.02), border: (1.0, 0.38, 0.12), glow: (1.0, 0.32, 0.08),
             mainText: "◎ SYNAPSE", subText: "神經網絡 • NEURAL LABS", vertical: false),
    SignSpec(dir: "assets/textures/hk_sign_static", width: 512, height: 256,
             bg: (0.05, 0.05, 0.06), border: (0.96, 0.92, 0.82), glow: (1.0, 0.92, 0.75),
             mainText: "STATIC 電訊", subText: "KOWLOON AUDIO & OPTICS", vertical: false),
    SignSpec(dir: "assets/textures/hk_sign_motel", width: 1024, height: 256,
             bg: (0.14, 0.02, 0.04), border: (1.0, 0.14, 0.24), glow: (1.0, 0.08, 0.18),
             mainText: "NO-TELL MOTEL", subText: "九龍賓館 • NO VACANCY", vertical: false),
    SignSpec(dir: "assets/textures/hk_sign_kiroshi", width: 512, height: 256,
             bg: (0.03, 0.07, 0.12), border: (0.22, 0.92, 1.0), glow: (0.15, 0.88, 1.0),
             mainText: "KIROSHI 光學", subText: "空きPOD有 • OPTICS", vertical: false),
    SignSpec(dir: "assets/textures/hk_sign_redspine", width: 256, height: 1024,
             bg: (0.12, 0.02, 0.04), border: (1.0, 0.18, 0.28), glow: (1.0, 0.10, 0.20),
             mainText: "新世紀大廈", subText: "CYBER-09", vertical: true),
]

for s in signs {
    generateSign(s)
}
generateTransparentNeon(
    dir: "assets/textures/hk_sign_24h",
    w: 1024, h: 256,
    parts: [("24 時間営業", (1.0, 0.86, 0.88), (1.0, 0.12, 0.22), CGRect(x: 20, y: 24, width: 984, height: 196), 148)]
)
generateTransparentNeon(
    dir: "assets/textures/hk_sign_hotel",
    w: 1024, h: 256,
    parts: [
        ("HO", (0.86, 0.96, 1.0), (0.18, 0.62, 1.0), CGRect(x: 40, y: 24, width: 340, height: 196), 156),
        ("テル", (1.0, 0.86, 0.88), (1.0, 0.14, 0.28), CGRect(x: 370, y: 24, width: 610, height: 196), 148),
    ]
)
generateRoad()
generateCrosswalk()
generateMegablockFacade()
generateMegablockRust()
generateMegablockGlass()
generateDecalsAndStreetSigns()
generateTowerFacade()
generateCommercialBillboard(
    dir: "assets/textures/hk_sign_billboard_1",
    bg1: (0.05, 0.10, 0.22), bg2: (0.78, 0.14, 0.42),
    title: "未来都市", sub: "DTR • CYBERNETICS", accent: (0.15, 0.88, 1.0)
)
generateCommercialBillboard(
    dir: "assets/textures/hk_sign_billboard_2",
    bg1: (0.14, 0.06, 0.03), bg2: (0.85, 0.44, 0.10),
    title: "九龍重工", sub: "NICOLA • TASTE THE LOVE", accent: (1.0, 0.78, 0.18)
)
