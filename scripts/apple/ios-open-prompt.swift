// Locate only the simulator's "Open in …?" confirmation, in normalized
// screen coordinates. AXe's accessibility selector can refuse a button
// drawn by SpringBoard over the running application.
import Foundation
import Vision

guard CommandLine.arguments.count == 2 else { exit(2) }
let screenshot = URL(fileURLWithPath: CommandLine.arguments[1])
func recognize(_ level: VNRequestTextRecognitionLevel) throws -> [VNRecognizedTextObservation] {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = level
    request.recognitionLanguages = ["en-US"]
    try VNImageRequestHandler(url: screenshot).perform([request])
    return request.results ?? []
}
// The accurate model may fail to initialize on a busy simulator host.
// A missing prompt is normal when iOS already delivered the callback.
guard let observations = (try? recognize(.accurate)) ?? (try? recognize(.fast)) else {
    FileHandle.standardError.write(Data("Vision could not read the simulator screenshot\n".utf8))
    exit(2)
}
let labels = observations.compactMap { result -> (String, CGRect)? in
    guard let text = result.topCandidates(1).first?.string else { return nil }
    return (text, result.boundingBox)
}
guard let (_, title) = labels.first(where: {
    $0.0.hasPrefix("Open in ") && $0.0.hasSuffix("?") && $0.0.contains("RMA")
}) else { exit(1) }
guard let (_, cancel) = labels.first(where: {
    $0.0 == "Cancel" && $0.1.midX < title.midX && title.midY - $0.1.midY > 0
        && title.midY - $0.1.midY < 0.12
}) else { exit(1) }
guard let (_, open) = labels.first(where: {
    $0.0 == "Open" && $0.1.midX > title.midX && abs($0.1.midY - cancel.midY) < 0.025
}) else { exit(1) }
print("\(open.midX) \(1 - open.midY)")
