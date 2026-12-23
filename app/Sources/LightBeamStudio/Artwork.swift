import AppKit
import ImageIO

/// Reads a design file into an SVG the engine can plan.
struct Artwork {
    let svg: Data
    let hasLinkedPicture: Bool

    static let types = ["svg", "png", "jpg", "jpeg", "heic", "tif", "tiff"]
    static func isPicture(_ url: URL) -> Bool { url.pathExtension.lowercased() != "svg" }

    init(_ url: URL) throws {
        if Self.isPicture(url) {
            svg = try Self.wrap(url)
            hasLinkedPicture = false
            return
        }
        guard var data = try? Data(contentsOf: url), !data.isEmpty else {
            throw EngineError("This file can't be read. It may have been moved or deleted.")
        }
        var text = String(decoding: data, as: UTF8.self)
        // The template's guides are for drawing against, not for engraving.
        if text.range(of: #"id\s*=\s*["']guides["']"#, options: [.regularExpression, .caseInsensitive]) != nil,
           let doc = try? XMLDocument(data: data, options: [.nodePreserveAll, .nodeLoadExternalEntitiesNever]),
           let found = try? doc.nodes(forXPath: "//*[@id='guides' or @id='Guides' or @id='GUIDES']"), !found.isEmpty {
            found.forEach { $0.detach() }
            data = doc.xmlData
            text = String(decoding: data, as: UTF8.self)
        }
        svg = data
        hasLinkedPicture = text.range(of: #"<image\b[^>]*?\bhref\s*=\s*["'](?!data:|#)"#, options: [.regularExpression, .caseInsensitive]) != nil
    }

    /// A picture that fills the card, turned to suit it. Its edges may be cropped.
    private static func wrap(_ url: URL) throws -> Data {
        // 3000 pixels on a card is already finer than the laser can draw.
        let options = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: 3000,
        ] as CFDictionary
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options),
              let png = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
        else { throw EngineError("This picture can't be read. It may be damaged, or have been moved or deleted.") }
        let (w, h) = image.width > image.height ? (83.82, 53.34) : (53.34, 83.82)
        return Data("""
        <svg xmlns="http://www.w3.org/2000/svg" width="\(w)mm" height="\(h)mm" viewBox="0 0 \(w) \(h)">\
        <image width="\(w)" height="\(h)" preserveAspectRatio="xMidYMid slice" href="data:image/png;base64,\(png.base64EncodedString())"/></svg>
        """.utf8)
    }
}
