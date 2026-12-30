#!/usr/bin/env swift
import AppKit
import CoreGraphics
import Foundation

let OUT_ROOT = "assets/maps/chongqing_cbd/textures"
let W = 2048
let H = 1024

func makeContext(_ w: Int, _ h: Int) -> CGContext {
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
    // Flip to top-left origin so drawing matches image coordinates
    ctx.translateBy(x: 0, y: CGFloat(h))
    ctx.scaleBy(x: 1, y: -1)
    return ctx
}

func rgb(_ r: Int, _ g: Int, _ b: Int, _ a: CGFloat = 1.0) -> CGColor {
    CGColor(red: CGFloat(r) / 255.0, green: CGFloat(g) / 255.0, blue: CGFloat(b) / 255.0, alpha: a)
}

func fillRect(_ ctx: CGContext, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ col: CGColor) {
    ctx.setFillColor(col)
    ctx.fill(CGRect(x: x, y: y, width: w, height: h))
}

func strokeRect(_ ctx: CGContext, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ col: CGColor, _ lw: CGFloat) {
    ctx.setStrokeColor(col)
    ctx.setLineWidth(lw)
    ctx.stroke(CGRect(x: x, y: y, width: w, height: h))
}

func drawLine(_ ctx: CGContext, _ x0: CGFloat, _ y0: CGFloat, _ x1: CGFloat, _ y1: CGFloat, _ col: CGColor, _ lw: CGFloat) {
    ctx.setStrokeColor(col)
    ctx.setLineWidth(lw)
    ctx.beginPath()
    ctx.move(to: CGPoint(x: x0, y: y0))
    ctx.addLine(to: CGPoint(x: x1, y: y1))
    ctx.strokePath()
}

func fillPoly(_ ctx: CGContext, _ pts: [(CGFloat, CGFloat)], _ fill: CGColor, _ stroke: CGColor? = nil, _ lw: CGFloat = 0) {
    ctx.beginPath()
    for (i, p) in pts.enumerated() {
        if i == 0 { ctx.move(to: CGPoint(x: p.0, y: p.1)) }
        else { ctx.addLine(to: CGPoint(x: p.0, y: p.1)) }
    }
    ctx.closePath()
    ctx.setFillColor(fill)
    ctx.fillPath()
    if let s = stroke, lw > 0 {
        ctx.beginPath()
        for (i, p) in pts.enumerated() {
            if i == 0 { ctx.move(to: CGPoint(x: p.0, y: p.1)) }
            else { ctx.addLine(to: CGPoint(x: p.0, y: p.1)) }
        }
        ctx.closePath()
        ctx.setStrokeColor(s)
        ctx.setLineWidth(lw)
        ctx.strokePath()
    }
}

func drawText(_ ctx: CGContext, _ text: String, _ x: CGFloat, _ y: CGFloat, size: CGFloat, fontName: String, color: NSColor) {
    let font = NSFont(name: fontName, size: size) ?? NSFont.boldSystemFont(ofSize: size)
    let attrs: [NSAttributedString.Key: Any] = [
        .font: font,
        .foregroundColor: color,
    ]
    let nsCtx = NSGraphicsContext(cgContext: ctx, flipped: true)
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = nsCtx
    (text as NSString).draw(at: NSPoint(x: x, y: y), withAttributes: attrs)
    NSGraphicsContext.restoreGraphicsState()
}

func saveImage(_ cgImg: CGImage, to path: String, png: Bool) {
    let rep = NSBitmapImageRep(cgImage: cgImg)
    let data: Data?
    if png {
        data = rep.representation(using: .png, properties: [:])
    } else {
        data = rep.representation(using: .jpeg, properties: [.compressionFactor: 0.90])
    }
    try! data!.write(to: URL(fileURLWithPath: path))
}

func resize(_ cgImg: CGImage, _ w: Int, _ h: Int) -> CGImage {
    let cs = CGColorSpaceCreateDeviceRGB()
    let ctx = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
        space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!
    ctx.interpolationQuality = .high
    ctx.draw(cgImg, in: CGRect(x: 0, y: 0, width: w, height: h))
    return ctx.makeImage()!
}

func savePbrPack(_ name: String, albCtx: CGContext, hgtCtx: CGContext, armCtx: CGContext) {
    let dir = "\(OUT_ROOT)/\(name)"
    try! FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)

    let albImg = albCtx.makeImage()!
    saveImage(albImg, to: "\(dir)/albedo.png", png: true)
    saveImage(resize(albImg, 256, 128), to: "\(dir)/albedo_low.jpg", png: false)

    // Generate normal map from height map R channel
    let hData = hgtCtx.data!.assumingMemoryBound(to: UInt8.self)
    let nCtx = CGContext(
        data: nil, width: W, height: H, bitsPerComponent: 8, bytesPerRow: W * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    )!
    let nData = nCtx.data!.assumingMemoryBound(to: UInt8.self)
    let strength: Float = 2.8
    for y in 0..<H {
        let ym = max(0, y - 1)
        let yp = min(H - 1, y + 1)
        for x in 0..<W {
            let xm = max(0, x - 1)
            let xp = min(W - 1, x + 1)
            let dx = (Float(hData[(y * W + xp) * 4]) - Float(hData[(y * W + xm) * 4])) / 255.0 * strength
            let dy = (Float(hData[(yp * W + x) * 4]) - Float(hData[(ym * W + x) * 4])) / 255.0 * strength
            let inv = 1.0 / sqrt(dx * dx + dy * dy + 1.0)
            let idx = (y * W + x) * 4
            nData[idx] = UInt8(clamping: Int((-dx * inv * 0.5 + 0.5) * 255.0))
            nData[idx + 1] = UInt8(clamping: Int((-dy * inv * 0.5 + 0.5) * 255.0))
            nData[idx + 2] = UInt8(clamping: Int((1.0 * inv * 0.5 + 0.5) * 255.0))
            nData[idx + 3] = 255
        }
    }
    let nImg = nCtx.makeImage()!
    saveImage(nImg, to: "\(dir)/normal.jpg", png: false)
    saveImage(resize(nImg, 256, 128), to: "\(dir)/normal_low.jpg", png: false)

    let armImg = armCtx.makeImage()!
    saveImage(armImg, to: "\(dir)/rough.jpg", png: false)
    saveImage(resize(armImg, 256, 128), to: "\(dir)/rough_low.jpg", png: false)
    print("[hero-tex] wrote \(dir) (\(W)x\(H))")
}

// =========================================================================
// 1. 重庆时代广场 (Times Square Shopping Mall)
// =========================================================================
func makeTimesSquare() {
    let alb = makeContext(W, H)
    let hgt = makeContext(W, H)
    let arm = makeContext(W, H)

    fillRect(alb, 0, 0, CGFloat(W), CGFloat(H), rgb(96, 99, 104))
    fillRect(hgt, 0, 0, CGFloat(W), CGFloat(H), rgb(140, 140, 140))
    // ARM: R=AO(240), G=Rough(145), B=Metal(25)
    fillRect(arm, 0, 0, CGFloat(W), CGFloat(H), rgb(240, 145, 25))

    // Left ashlar stone pier
    fillRect(alb, 0, 0, 760, CGFloat(H), rgb(124, 127, 130))
    for y in stride(from: 0, to: H, by: 36) {
        drawLine(alb, 0, CGFloat(y), 760, CGFloat(y), rgb(86, 89, 92), 2)
        drawLine(hgt, 0, CGFloat(y), 760, CGFloat(y), rgb(80, 80, 80), 2)
    }
    for x in stride(from: 0, to: 760, by: 96) {
        drawLine(alb, CGFloat(x), 0, CGFloat(x), CGFloat(H), rgb(98, 101, 105), 2)
    }

    // Far-left Cartier burgundy watch billboard
    fillRect(alb, 18, 14, 478, 612, rgb(32, 30, 32))
    fillRect(alb, 28, 24, 458, 592, rgb(66, 16, 22))
    alb.setFillColor(rgb(108, 24, 30))
    alb.fillEllipse(in: CGRect(x: 90, y: 120, width: 330, height: 400))
    fillRect(alb, 220, 160, 74, 320, rgb(142, 108, 84))
    alb.setFillColor(rgb(214, 184, 140))
    alb.fillEllipse(in: CGRect(x: 186, y: 240, width: 142, height: 142))
    alb.setFillColor(rgb(244, 240, 232))
    alb.fillEllipse(in: CGRect(x: 202, y: 256, width: 110, height: 110))
    drawLine(alb, 257, 311, 257, 272, rgb(35, 35, 42), 5)
    drawLine(alb, 257, 311, 290, 324, rgb(35, 35, 42), 4)
    drawText(alb, "Cartier", 245, 44, size: 64, fontName: "Georgia-BoldItalic", color: NSColor(white: 0.96, alpha: 1))
    fillRect(arm, 28, 24, 458, 592, rgb(245, 75, 20))

    // Cartier gold-grid ground storefront
    fillRect(alb, 16, 644, 480, 380, rgb(28, 24, 18))
    fillRect(alb, 28, 656, 456, 209, rgb(150, 124, 54))
    for gx in stride(from: 28, to: 484, by: 38) {
        drawLine(alb, CGFloat(gx), 656, CGFloat(gx), 865, rgb(108, 86, 34), 3)
    }
    for gy in stride(from: 656, to: 865, by: 38) {
        drawLine(alb, 28, CGFloat(gy), 484, CGFloat(gy), rgb(108, 86, 34), 3)
    }
    drawText(alb, "Cartier", 132, 720, size: 74, fontName: "Georgia-BoldItalic", color: NSColor(white: 0.98, alpha: 1))
    fillRect(alb, 24, 865, 464, 55, rgb(176, 162, 134))
    fillRect(alb, 28, 920, 456, 104, rgb(26, 24, 22))
    fillRect(arm, 28, 656, 456, 209, rgb(245, 65, 145))

    // Vertical directory pylon
    fillRect(alb, 560, 20, 170, 148, rgb(38, 118, 168))
    drawText(alb, "顺电", 596, 28, size: 46, fontName: "STHeitiSC-Medium", color: .white)
    drawText(alb, "sundan", 594, 86, size: 28, fontName: "HelveticaNeue-Bold", color: .white)
    drawText(alb, "L5", 624, 122, size: 30, fontName: "HelveticaNeue-Bold", color: .white)

    fillRect(alb, 560, 174, 170, 148, rgb(42, 34, 30))
    drawText(alb, "Ole'", 602, 188, size: 46, fontName: "Georgia-BoldItalic", color: NSColor(white: 0.94, alpha: 1))
    drawText(alb, "精品超市", 594, 246, size: 24, fontName: "STHeitiSC-Medium", color: NSColor(white: 0.88, alpha: 1))
    drawText(alb, "B1", 624, 280, size: 28, fontName: "HelveticaNeue-Bold", color: .white)

    fillRect(alb, 560, 328, 170, 146, rgb(116, 48, 92))
    drawText(alb, "时尚生活", 584, 346, size: 30, fontName: "STHeitiSC-Medium", color: .white)
    drawText(alb, "之旅", 608, 392, size: 30, fontName: "STHeitiSC-Medium", color: .white)

    fillRect(alb, 560, 480, 170, 146, rgb(118, 22, 84))
    strokeRect(alb, 606, 498, 78, 76, rgb(245, 235, 242), 5)
    drawText(alb, "重庆时代广场", 574, 586, size: 22, fontName: "STHeitiSC-Medium", color: .white)

    // 4-bay white camellia filigree curtain wall
    let bayW: CGFloat = 310
    for b in 0..<4 {
        let bx0 = 774 + CGFloat(b) * (bayW + 6)
        fillRect(alb, bx0, 12, bayW, 614, rgb(154, 158, 164))
        for fy in [155, 310, 465] {
            fillRect(alb, bx0, CGFloat(fy), bayW, 38, rgb(120, 124, 130))
        }
        // Camellia rosette rings
        alb.setStrokeColor(rgb(230, 232, 236))
        alb.setLineWidth(3.5)
        hgt.setStrokeColor(rgb(220, 220, 220))
        hgt.setLineWidth(3.5)
        for cy in stride(from: 46, to: 610, by: 68) {
            for cx in stride(from: Int(bx0) + 38, to: Int(bx0 + bayW) - 20, by: 68) {
                for r in [11, 21, 31] {
                    let rect = CGRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2)
                    alb.strokeEllipse(in: rect)
                    hgt.strokeEllipse(in: rect)
                }
            }
        }
        strokeRect(alb, bx0, 12, bayW, 614, rgb(82, 86, 92), 6)
        for mx in stride(from: bx0 + 78, to: bx0 + bayW, by: 78) {
            drawLine(alb, mx, 12, mx, 626, rgb(96, 100, 106), 3)
            drawLine(hgt, mx, 12, mx, 626, rgb(200, 200, 200), 3)
        }
        for my in stride(from: 12, to: 626, by: 154) {
            drawLine(alb, bx0, CGFloat(my), bx0 + bayW, CGFloat(my), rgb(92, 96, 102), 4)
        }
        fillRect(arm, bx0, 12, bayW, 614, rgb(245, 50, 75))
    }

    // Ground floor luxury storefronts: Ermenegildo Zegna
    fillRect(alb, 560, 636, 620, 388, rgb(22, 24, 28))
    for ly in stride(from: 642, to: 920, by: 10) {
        drawLine(alb, 564, CGFloat(ly), 1176, CGFloat(ly), rgb(44, 46, 50), 3)
        drawLine(hgt, 564, CGFloat(ly), 1176, CGFloat(ly), rgb(195, 195, 195), 2)
    }
    drawText(alb, "Ermenegildo Zegna", 650, 718, size: 48, fontName: "Georgia-Bold", color: .white)
    fillRect(alb, 620, 880, 500, 138, rgb(48, 42, 34))
    fillRect(alb, 760, 910, 160, 100, rgb(170, 148, 108))
    fillRect(arm, 560, 636, 620, 388, rgb(235, 80, 60))

    // Lobby bay
    fillRect(alb, 1186, 636, 174, 388, rgb(56, 66, 82))
    fillRect(alb, 1210, 660, 126, 360, rgb(38, 48, 62))
    fillRect(arm, 1186, 636, 174, 388, rgb(245, 38, 50))

    // LOUIS VUITTON diamond-mesh glass
    fillRect(alb, 1366, 636, 672, 388, rgb(118, 134, 154))
    fillRect(alb, 1470, 740, 320, 170, rgb(92, 140, 214))
    for k in stride(from: -400, to: 900, by: 26) {
        let x0 = CGFloat(1366 + k)
        drawLine(alb, x0, 636, x0 + 390, 1024, rgb(66, 74, 86), 2)
        drawLine(alb, x0 + 390, 636, x0, 1024, rgb(66, 74, 86), 2)
    }
    drawText(alb, "LOUIS VUITTON", 1420, 672, size: 54, fontName: "HelveticaNeue-Bold", color: NSColor(white: 0.12, alpha: 1))
    fillRect(alb, 1366, 924, 672, 100, rgb(198, 196, 190))
    fillRect(arm, 1366, 636, 672, 288, rgb(245, 42, 110))

    savePbrPack("cq_hero_times_square", albCtx: alb, hgtCtx: hgt, armCtx: arm)
}

// =========================================================================
// 2. 金鹰财富中心 (Eagle Fortune Shopping Mall)
// =========================================================================
func makeEagleFortune() {
    let alb = makeContext(W, H)
    let hgt = makeContext(W, H)
    let arm = makeContext(W, H)

    fillRect(alb, 0, 0, CGFloat(W), CGFloat(H), rgb(44, 46, 52))
    fillRect(hgt, 0, 0, CGFloat(W), CGFloat(H), rgb(130, 130, 130))
    fillRect(arm, 0, 0, CGFloat(W), CGFloat(H), rgb(235, 95, 110))

    // Top signage fascia
    fillRect(alb, 0, 0, CGFloat(W), 115, rgb(56, 58, 64))
    drawText(alb, "金 鹰 财 富 中 心", 340, 16, size: 78, fontName: "STHeitiSC-Medium", color: NSColor(white: 0.94, alpha: 1))

    // Voronoi colorful glass polygons
    let polys: ([ (CGFloat, CGFloat) ], CGColor) = ([(0, 0)], rgb(0, 0, 0))
    _ = polys
    let facets: [([(CGFloat, CGFloat)], CGColor)] = [
        ([(40, 130), (340, 125), (410, 270), (140, 310)], rgb(142, 116, 128)),
        ([(370, 125), (760, 130), (880, 235), (435, 255)], rgb(178, 192, 154)),
        ([(790, 130), (1320, 125), (1240, 235), (900, 225)], rgb(166, 184, 152)),
        ([(1350, 130), (1650, 130), (1480, 280), (1265, 245)], rgb(118, 144, 178)),
        ([(1675, 135), (1990, 135), (1990, 495), (1515, 310)], rgb(124, 152, 192)),
        ([(40, 330), (260, 320), (380, 505), (40, 505)], rgb(176, 158, 126)),
        ([(290, 310), (470, 285), (560, 505), (400, 505)], rgb(126, 136, 146)),
        ([(520, 275), (1024, 215), (1390, 310), (1280, 505), (640, 505)], rgb(92, 108, 112)),
        ([(1415, 325), (1560, 330), (1660, 505), (1310, 505)], rgb(146, 122, 132)),
    ]
    for (pts, col) in facets {
        fillPoly(alb, pts, col, rgb(36, 38, 44), 18)
        fillPoly(hgt, pts, rgb(95, 95, 95), rgb(235, 235, 235), 18)
        fillPoly(arm, pts, rgb(245, 40, 60))
    }

    // Central white emblem
    alb.setFillColor(rgb(235, 238, 240))
    alb.fillEllipse(in: CGRect(x: 956, y: 315, width: 136, height: 136))
    alb.setStrokeColor(rgb(46, 50, 58))
    alb.setLineWidth(6)
    alb.strokeEllipse(in: CGRect(x: 974, y: 333, width: 100, height: 100))

    // Mid-level canopy overhang
    fillRect(alb, 0, 515, CGFloat(W), 40, rgb(96, 98, 102))
    drawLine(alb, 0, 552, CGFloat(W), 552, rgb(215, 190, 128), 5)
    fillRect(hgt, 0, 515, CGFloat(W), 40, rgb(245, 245, 245))

    // Double-height black + gold pinstripe GUCCI podium
    fillRect(alb, 0, 555, CGFloat(W), 469, rgb(22, 20, 22))
    fillRect(arm, 0, 555, CGFloat(W), 469, rgb(240, 72, 130))
    for gx in stride(from: 36, to: W, by: 72) {
        let fx = CGFloat(gx)
        drawLine(alb, fx, 555, fx, CGFloat(H), rgb(202, 172, 104), 5)
        alb.setFillColor(rgb(235, 204, 128, 0.85))
        alb.fillEllipse(in: CGRect(x: fx - 12, y: 555, width: 24, height: 34))
        drawLine(hgt, fx, 555, fx, CGFloat(H), rgb(220, 220, 220), 5)
        drawLine(arm, fx, 555, fx, CGFloat(H), rgb(245, 55, 230), 5)
    }

    drawText(alb, "G  U  C  C  I", 330, 610, size: 132, fontName: "Georgia-Bold", color: NSColor(red: 0.91, green: 0.88, blue: 0.82, alpha: 1))

    // Ground display vitrines
    fillRect(alb, 240, 810, 500, 210, rgb(178, 162, 114))
    drawText(alb, "G U C C I", 365, 822, size: 42, fontName: "Georgia-Bold", color: NSColor(white: 0.98, alpha: 1))
    fillRect(alb, 265, 895, 450, 123, rgb(42, 34, 28))
    drawLine(alb, 275, 935, 705, 935, rgb(162, 132, 78), 4)
    drawLine(alb, 275, 975, 705, 975, rgb(162, 132, 78), 4)

    fillRect(alb, 1520, 825, 340, 195, rgb(142, 120, 102))
    alb.setStrokeColor(rgb(245, 222, 152))
    alb.setLineWidth(6)
    alb.strokeEllipse(in: CGRect(x: 1645, y: 848, width: 90, height: 90))
    fillRect(alb, 1550, 950, 280, 70, rgb(32, 26, 22))

    savePbrPack("cq_hero_eagle_fortune", albCtx: alb, hgtCtx: hgt, armCtx: arm)
}

// =========================================================================
// 3. SE Corner Mall (Rolex / Agricultural Bank / Colorful Glass / Corner LED)
// =========================================================================
func makeRolexMall() {
    let alb = makeContext(W, H)
    let hgt = makeContext(W, H)
    let arm = makeContext(W, H)

    fillRect(alb, 0, 0, CGFloat(W), CGFloat(H), rgb(34, 36, 40))
    fillRect(hgt, 0, 0, CGFloat(W), CGFloat(H), rgb(140, 140, 140))
    fillRect(arm, 0, 0, CGFloat(W), CGFloat(H), rgb(235, 110, 55))

    // Cantilevered grey cornice + vertical brackets
    fillRect(alb, 0, 0, CGFloat(W), 44, rgb(104, 108, 112))
    fillRect(alb, 0, 44, CGFloat(W), 61, rgb(58, 62, 68))
    for bx in stride(from: 48, to: W, by: 110) {
        fillRect(alb, CGFloat(bx), 44, 20, 61, rgb(124, 128, 132))
        fillRect(hgt, CGFloat(bx), 44, 20, 61, rgb(225, 225, 225))
    }

    // Left wing colorful gridded glass bays
    let leftColors = [
        [rgb(136, 148, 96), rgb(146, 128, 86), rgb(156, 124, 132), rgb(168, 148, 88)],
        [rgb(74, 88, 98), rgb(94, 118, 92), rgb(118, 134, 90), rgb(88, 108, 122)],
    ]
    for row in 0..<2 {
        for col in 0..<4 {
            let x0 = CGFloat(12 + col * 144)
            let y0 = CGFloat(118 + row * 322)
            fillRect(alb, x0, y0, 132, 306, leftColors[row][col])
            strokeRect(alb, x0, y0, 132, 306, rgb(28, 30, 34), 5)
            for gx in stride(from: x0 + 33, to: x0 + 132, by: 33) {
                drawLine(alb, gx, y0, gx, y0 + 306, rgb(42, 46, 50), 2)
            }
            for gy in stride(from: y0 + 50, to: y0 + 306, by: 50) {
                drawLine(alb, x0, gy, x0 + 132, gy, rgb(42, 46, 50), 2)
            }
            fillRect(arm, x0, y0, 132, 306, rgb(245, 38, 45))
        }
    }

    // Center 3-story vertical electric-blue corner LED screen
    fillRect(alb, 605, 62, 515, 956, rgb(22, 24, 28))
    fillRect(alb, 620, 76, 485, 928, rgb(28, 96, 232))
    alb.setFillColor(rgb(56, 134, 248))
    alb.fillEllipse(in: CGRect(x: 760, y: 170, width: 280, height: 280))
    alb.setFillColor(rgb(238, 242, 248))
    alb.fillEllipse(in: CGRect(x: 815, y: 480, width: 150, height: 150))
    alb.setFillColor(rgb(218, 36, 46))
    alb.fillEllipse(in: CGRect(x: 830, y: 495, width: 120, height: 60))
    let vertChars = Array("百事挑赞由你点赞")
    for (i, ch) in vertChars.enumerated() {
        drawText(alb, String(ch), 642, CGFloat(140 + i * 56), size: 42, fontName: "STHeitiSC-Medium", color: .white)
    }
    fillRect(alb, 640, 785, 445, 203, rgb(236, 240, 248))
    drawText(alb, "LIVE FOR NOW", 705, 845, size: 42, fontName: "HelveticaNeue-Bold", color: NSColor(red: 0.11, green: 0.34, blue: 0.83, alpha: 1))
    fillRect(arm, 620, 76, 485, 928, rgb(250, 45, 20))

    // Right wing upper colorful glass
    let rightCols = [rgb(118, 148, 110), rgb(104, 132, 152), rgb(168, 136, 142), rgb(156, 168, 102)]
    for (i, c) in rightCols.enumerated() {
        let x0 = CGFloat(1140 + i * 222)
        fillRect(alb, x0, 118, 210, 310, c)
        strokeRect(alb, x0, 118, 210, 310, rgb(28, 30, 34), 5)
        for gx in stride(from: x0 + 52, to: x0 + 210, by: 52) {
            drawLine(alb, gx, 118, gx, 428, rgb(42, 46, 50), 2)
        }
        for gy in stride(from: 168, to: 428, by: 52) {
            drawLine(alb, x0, CGFloat(gy), x0 + 210, CGFloat(gy), rgb(42, 46, 50), 2)
        }
        fillRect(arm, x0, 118, 210, 310, rgb(245, 38, 45))
    }

    // Right wing horizontal LED screen
    fillRect(alb, 1140, 444, 675, 316, rgb(22, 24, 28))
    fillRect(alb, 1152, 456, 651, 292, rgb(228, 202, 220))
    fillRect(alb, 1152, 650, 651, 98, rgb(228, 142, 178))
    drawText(alb, "梦幻桃源", 1340, 500, size: 72, fontName: "STHeitiSC-Medium", color: NSColor(red: 0.34, green: 0.14, blue: 0.23, alpha: 1))
    drawText(alb, "解放碑商业广场 旗舰展演", 1255, 674, size: 32, fontName: "STHeitiSC-Medium", color: .white)
    fillRect(arm, 1152, 456, 651, 292, rgb(250, 48, 20))

    // Far-right vertical glass strip
    fillRect(alb, 1830, 448, 208, 572, rgb(78, 92, 96))
    strokeRect(alb, 1830, 448, 208, 572, rgb(28, 30, 34), 5)
    fillRect(arm, 1830, 448, 208, 572, rgb(245, 36, 45))

    // Ground storefronts: CRD 克徕帝
    fillRect(alb, 12, 778, 578, 246, rgb(32, 30, 30))
    fillRect(alb, 28, 796, 242, 116, rgb(168, 162, 152))
    fillRect(alb, 290, 796, 284, 116, rgb(26, 24, 24))
    drawText(alb, "CRD 克徕帝", 316, 825, size: 38, fontName: "STHeitiSC-Medium", color: NSColor(white: 0.92, alpha: 1))

    // ROLEX storefront
    fillRect(alb, 1142, 778, 453, 246, rgb(210, 204, 190))
    fillRect(alb, 1166, 798, 405, 134, rgb(190, 186, 174))
    strokeRect(alb, 1166, 798, 405, 134, rgb(136, 132, 122), 4)
    let cx: CGFloat = 1368
    fillPoly(alb, [(cx - 24, 846), (cx - 32, 814), (cx - 12, 834), (cx, 806), (cx + 12, 834), (cx + 32, 814), (cx + 24, 846)], rgb(214, 178, 62))
    drawText(alb, "ROLEX", 1265, 854, size: 58, fontName: "Georgia-Bold", color: NSColor(red: 0.07, green: 0.39, blue: 0.23, alpha: 1))
    fillRect(alb, 1210, 936, 315, 88, rgb(64, 56, 42))

    // 中国农业银行 (Agricultural Bank of China)
    fillRect(alb, 1605, 778, 219, 246, rgb(224, 226, 222))
    alb.setFillColor(rgb(14, 118, 92))
    alb.fillEllipse(in: CGRect(x: 1620, y: 814, width: 44, height: 44))
    drawText(alb, "中国农业银行", 1670, 822, size: 22, fontName: "STHeitiSC-Medium", color: NSColor(red: 0.05, green: 0.41, blue: 0.32, alpha: 1))
    fillRect(alb, 1618, 910, 194, 114, rgb(38, 46, 44))

    savePbrPack("cq_hero_rolex_mall", albCtx: alb, hgtCtx: hgt, armCtx: arm)
}

// =========================================================================
// 4. 重百大楼 (Chongqing Department Store)
// =========================================================================
func makeChongbai() {
    let alb = makeContext(W, H)
    let hgt = makeContext(W, H)
    let arm = makeContext(W, H)

    fillRect(alb, 0, 0, CGFloat(W), CGFloat(H), rgb(158, 140, 112))
    fillRect(hgt, 0, 0, CGFloat(W), CGFloat(H), rgb(150, 150, 150))
    fillRect(arm, 0, 0, CGFloat(W), CGFloat(H), rgb(240, 155, 12))

    // Warm ochre-tan gridded granite cladding
    for y in stride(from: 0, to: H, by: 42) {
        drawLine(alb, 0, CGFloat(y), CGFloat(W), CGFloat(y), rgb(116, 100, 78), 3)
        drawLine(hgt, 0, CGFloat(y), CGFloat(W), CGFloat(y), rgb(85, 85, 85), 3)
    }
    for x in stride(from: 0, to: W, by: 64) {
        drawLine(alb, CGFloat(x), 0, CGFloat(x), CGFloat(H), rgb(124, 108, 84), 2)
        drawLine(hgt, CGFloat(x), 0, CGFloat(x), CGFloat(H), rgb(100, 100, 100), 2)
    }

    // Stepped penthouse louver band + dark green rooftop lettering
    fillRect(alb, 280, 0, 1460, 108, rgb(128, 112, 88))
    for ly in stride(from: 10, to: 104, by: 14) {
        drawLine(alb, 290, CGFloat(ly), 1730, CGFloat(ly), rgb(78, 68, 54), 5)
        drawLine(hgt, 290, CGFloat(ly), 1730, CGFloat(ly), rgb(90, 90, 90), 4)
    }
    drawText(alb, "重庆百货大楼股份有限公司", 310, 52, size: 54, fontName: "STHeitiSC-Medium", color: NSColor(red: 0.12, green: 0.30, blue: 0.18, alpha: 1))

    // Right dark-tinted glass atrium bay
    fillRect(alb, 1570, 140, 466, 884, rgb(64, 72, 68))
    strokeRect(alb, 1570, 140, 466, 884, rgb(126, 112, 88), 8)
    for gy in stride(from: 140, to: 1024, by: 96) {
        drawLine(alb, 1570, CGFloat(gy), 2036, CGFloat(gy), rgb(42, 48, 46), 4)
    }
    for gx in stride(from: 1570, to: 2036, by: 76) {
        drawLine(alb, CGFloat(gx), 140, CGFloat(gx), 1024, rgb(42, 48, 46), 3)
    }
    fillRect(arm, 1570, 140, 466, 884, rgb(245, 42, 45))

    // Massive recessed central LED display frame
    fillRect(alb, 205, 128, 1280, 474, rgb(38, 34, 30))
    fillRect(hgt, 205, 128, 1280, 474, rgb(60, 60, 60))
    fillRect(alb, 232, 152, 1226, 426, rgb(226, 240, 248))
    fillRect(alb, 232, 152, 1226, 72, rgb(24, 108, 186))
    drawText(alb, "商社电器 旗舰店   解放碑步行街", 340, 164, size: 42, fontName: "STHeitiSC-Medium", color: .white)
    drawText(alb, "9月25-27日", 370, 258, size: 112, fontName: "STHeitiSC-Medium", color: NSColor(red: 0.10, green: 0.38, blue: 0.70, alpha: 1))
    drawText(alb, "商社电器 旗舰店  解放碑步行街", 445, 408, size: 40, fontName: "STHeitiSC-Medium", color: NSColor(red: 0.14, green: 0.34, blue: 0.58, alpha: 1))
    fillPoly(alb, [(520, 578), (1120, 510), (1458, 482), (1458, 578)], rgb(214, 36, 30))
    fillRect(arm, 232, 152, 1226, 426, rgb(250, 52, 20))

    // Green 3D 重百大楼 signage band below LED
    drawText(alb, "重  百  大  楼", 560, 616, size: 58, fontName: "STHeitiSC-Medium", color: NSColor(red: 0.13, green: 0.31, blue: 0.19, alpha: 1))

    // Two-story dark-bronze framed retail display windows
    let winBoxes: [(CGFloat, CGFloat, CGFloat, CGFloat)] = [
        (215, 705, 365, 210),
        (600, 705, 510, 210),
        (1130, 705, 350, 210),
    ]
    for (x0, y0, bw, bh) in winBoxes {
        fillRect(alb, x0, y0, bw, bh, rgb(118, 28, 46))
        strokeRect(alb, x0, y0, bw, bh, rgb(56, 46, 36), 8)
        let cx = x0 + bw * 0.5
        let cy = y0 + bh * 0.5
        alb.setStrokeColor(rgb(232, 168, 192))
        alb.setLineWidth(5)
        alb.strokeEllipse(in: CGRect(x: cx - 78, y: cy - 78, width: 156, height: 156))
        alb.setStrokeColor(rgb(245, 204, 128))
        alb.setLineWidth(4)
        alb.strokeEllipse(in: CGRect(x: cx - 44, y: cy - 44, width: 88, height: 88))
        drawLine(alb, x0, cy, x0 + bw, cy, rgb(62, 52, 40), 8)
        fillRect(arm, x0, y0, bw, bh, rgb(245, 40, 45))
    }

    // Ground entrance canopy & warm lit doors
    fillRect(alb, 210, 922, 1275, 102, rgb(42, 34, 28))
    for dx in stride(from: 250, to: 1420, by: 190) {
        fillRect(alb, CGFloat(dx), 938, 140, 84, rgb(182, 152, 98))
        strokeRect(alb, CGFloat(dx), 938, 140, 84, rgb(58, 48, 38), 5)
    }

    savePbrPack("cq_hero_chongbai", albCtx: alb, hgtCtx: hgt, armCtx: arm)
}

makeTimesSquare()
makeEagleFortune()
makeRolexMall()
makeChongbai()
print("[hero-tex] all 4 Jiefangbei CBD hero facades generated.")
