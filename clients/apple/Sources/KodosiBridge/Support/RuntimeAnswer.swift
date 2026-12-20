import Foundation

/// The bytes of a runtime call that writes its answer into a buffer and returns the answer's length.
/// An answer longer than the first buffer is asked for again, into a buffer of that length.
public func runtimeAnswer(first: Int = 4096, _ ask: (UnsafeMutablePointer<UInt8>?, UInt) -> Int64) -> Data? {
    var out = Data(count: first)
    func read() -> Int {
        out.withUnsafeMutableBytes { buffer in
            Int(ask(buffer.bindMemory(to: UInt8.self).baseAddress, UInt(buffer.count)))
        }
    }
    var length = read()
    if length > out.count {
        out = Data(count: length)
        length = read()
    }
    return (0 ... out.count).contains(length) ? out.prefix(length) : nil
}
