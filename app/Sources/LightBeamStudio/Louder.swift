import AVFoundation

/// Makes a recording louder as it is loaded. The file itself never changes.
enum Louder {
    /// The highest a peak may reach, so that nothing distorts.
    private static let top: Float = 0.89

    /// The sound `db` louder, as a WAV file in memory. Peaks that would go too high are turned down
    /// smoothly around them. Nil if the file can't be read.
    static func wav(_ url: URL, by db: Double) -> Data? {
        guard let file = try? AVAudioFile(forReading: url), file.length > 0,
              let b = AVAudioPCMBuffer(pcmFormat: file.processingFormat, frameCapacity: AVAudioFrameCount(file.length)),
              (try? file.read(into: b)) != nil, b.frameLength > 0, let all = b.floatChannelData else { return nil }
        let n = Int(b.frameLength), channels = Int(b.format.channelCount), rate = b.format.sampleRate
        let gain = Float(pow(10, db / 20))
        // What each moment may be multiplied by, with all channels together so the sound stays in place.
        let most = (0..<n).map { i in
            let peak = (0..<channels).reduce(Float(0)) { max($0, abs(all[$1][i])) } * gain
            return peak > top ? top / peak : 1
        }
        // Go down 5 ms ahead of a peak, and come back up over about 0.1 s.
        let ahead = max(1, Int(0.005 * rate)), back = Float(1 - exp(-1 / (0.1 * rate)))
        var held = [Float](repeating: 1, count: n), now: Float = 1
        for i in 0..<n {
            now = min(now + (1 - now) * back, most[i...min(n - 1, i + ahead)].min()!)
            held[i] = now
        }
        var sum = Float(ahead + 1) * held[0], out = [Int16]()
        out.reserveCapacity(n * channels)
        for i in 0..<n {
            sum += held[i] - held[max(0, i - ahead - 1)]
            let k = gain * sum / Float(ahead + 1)
            for c in 0..<channels { out.append(Int16((max(-1, min(1, all[c][i] * k)) * 32767).rounded()).littleEndian) }
        }
        var d = Data()
        func put<T: FixedWidthInteger>(_ v: T) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        let bytes = UInt32(out.count * 2), frame = UInt16(channels * 2)
        d.append(contentsOf: Array("RIFF".utf8)); put(36 + bytes); d.append(contentsOf: Array("WAVEfmt ".utf8))
        put(UInt32(16)); put(UInt16(1)); put(UInt16(channels)); put(UInt32(rate)); put(UInt32(rate) * UInt32(frame)); put(frame); put(UInt16(16))
        d.append(contentsOf: Array("data".utf8)); put(bytes)
        out.withUnsafeBytes { d.append(contentsOf: $0) }
        return d
    }
}
