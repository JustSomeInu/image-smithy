// Generates src-tauri/tests/fixtures/rot6_gps.heic with Apple's own HEIC
// encoder (ImageIO): a 64×32 image, red left half / blue right half, stored
// with orientation 6 (HEIF `irot` + EXIF Orientation), a GPS position, Make
// "Apple", a Display P3 ICC profile and an embedded thumbnail (like an
// iPhone). Displayed upright it is 32×64, red on top.
// Usage: swift scripts/make-heic-fixture.swift <out.heic>
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let (w, h) = (64, 32)
let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                    space: CGColorSpace(name: CGColorSpace.displayP3)!,
                    bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)!
ctx.setFillColor(red: 1, green: 0, blue: 0, alpha: 1)
ctx.fill(CGRect(x: 0, y: 0, width: w / 2, height: h))
ctx.setFillColor(red: 0, green: 0, blue: 1, alpha: 1)
ctx.fill(CGRect(x: w / 2, y: 0, width: w / 2, height: h))
let img = ctx.makeImage()!

let url = URL(fileURLWithPath: CommandLine.arguments[1])
let dst = CGImageDestinationCreateWithURL(url as CFURL, UTType.heic.identifier as CFString, 1, nil)!
let props: [CFString: Any] = [
    kCGImageDestinationLossyCompressionQuality: 0.9,
    kCGImageDestinationEmbedThumbnail: true,
    kCGImagePropertyOrientation: 6,
    kCGImagePropertyGPSDictionary: [kCGImagePropertyGPSLatitude: 48.2, kCGImagePropertyGPSLatitudeRef: "N",
                                    kCGImagePropertyGPSLongitude: 16.37, kCGImagePropertyGPSLongitudeRef: "E"],
    kCGImagePropertyTIFFDictionary: [kCGImagePropertyTIFFMake: "Apple", kCGImagePropertyTIFFModel: "Fixture"],
]
CGImageDestinationAddImage(dst, img, props as CFDictionary)
guard CGImageDestinationFinalize(dst) else { fatalError("HEIC encode failed") }
