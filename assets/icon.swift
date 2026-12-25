// Draws the icons: swift assets/icon.swift <assetscan|console> <size> <file.png>
import AppKit
let kind = CommandLine.arguments[1], size = Double(CommandLine.arguments[2])!, file = CommandLine.arguments[3]
let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size), pixelsHigh: Int(size), bitsPerSample: 8,
  samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
let u = size / 100
func box(_ x: Double, _ y: Double, _ w: Double, _ h: Double, _ r: Double, _ c: NSColor) {
  c.setFill(); NSBezierPath(roundedRect: NSRect(x: x*u, y: y*u, width: w*u, height: h*u), xRadius: r*u, yRadius: r*u).fill() }
let blue = NSColor(red: 0.12, green: 0.37, blue: 0.75, alpha: 1), dark = NSColor(red: 0.11, green: 0.16, blue: 0.24, alpha: 1)
let back = kind == "assetscan" ? blue : dark
box(8, 8, 84, 84, 19, back)
box(22, 38, 56, 38, 5, .white); box(27, 43, 46, 28, 2, back)
box(44, 30, 12, 9, 0, .white); box(33, 25, 34, 6, 3, .white)
if kind == "assetscan" { box(33, 60, 34, 4, 2, .white); box(33, 50, 22, 4, 2, .white) }
else { for (x, h) in [(33.0, 9.0), (44.0, 15.0), (55.0, 21.0)] { box(x, 46, 8, h, 1, .white) } }
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: file))
