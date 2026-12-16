import Foundation
import XCTest

@testable import Prompty

/// File-reference containment must fully resolve multi-hop symlinks (spec §2.5).
final class FileReferenceSymlinkTests: XCTestCase {

  private var directory: URL!

  override func setUpWithError() throws {
    directory = FileManager.default.temporaryDirectory
      .appendingPathComponent("prompty_symlink_\(UUID().uuidString)")
    try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
  }

  override func tearDownWithError() throws {
    try? FileManager.default.removeItem(at: directory)
  }

  private func link(_ link: URL, to destination: String) throws {
    do {
      try FileManager.default.createSymbolicLink(atPath: link.path, withDestinationPath: destination)
    } catch {
      throw XCTSkip("symlinks are not available: \(error)")
    }
  }

  /// Creates external/secret.txt, prompts/, and a relative prompts/sub -> .. link.
  private func twoHopFixture() throws -> URL {
    let external = directory.appendingPathComponent("external")
    try FileManager.default.createDirectory(at: external, withIntermediateDirectories: true)
    try "secret".write(to: external.appendingPathComponent("secret.txt"), atomically: true, encoding: .utf8)
    let prompts = directory.appendingPathComponent("prompts")
    try FileManager.default.createDirectory(at: prompts, withIntermediateDirectories: true)
    try link(prompts.appendingPathComponent("sub"), to: "..")
    return prompts
  }

  private func writePrompt(_ dir: URL, ref: String) throws -> String {
    let path = dir.appendingPathComponent("t.prompty")
    try "---\nname: t\ndescription: \"${file:\(ref)}\"\n---\nHello\n"
      .write(to: path, atomically: true, encoding: .utf8)
    return path.path
  }

  private func assertFileReferenceError(_ path: String, file: StaticString = #filePath, line: UInt = #line) {
    XCTAssertThrowsError(try Loader.load(path: path), file: file, line: line) { error in
      guard case .fileReference = error as? LoadError else {
        return XCTFail("expected LoadError.fileReference, got \(error)", file: file, line: line)
      }
    }
  }

  func testTwoHopDirectorySymlinkEscapeRejected() throws {
    let prompts = try twoHopFixture()
    try link(prompts.appendingPathComponent("assets"), to: "sub/external")
    assertFileReferenceError(try writePrompt(prompts, ref: "assets/secret.txt"))
  }

  func testTwoHopLeafSymlinkEscapeRejected() throws {
    let prompts = try twoHopFixture()
    try link(prompts.appendingPathComponent("notes.txt"), to: "sub/external/secret.txt")
    assertFileReferenceError(try writePrompt(prompts, ref: "notes.txt"))
  }

  func testInBundleSymlinkLoads() throws {
    let prompts = directory.appendingPathComponent("prompts")
    let real = prompts.appendingPathComponent("real")
    try FileManager.default.createDirectory(at: real, withIntermediateDirectories: true)
    try "in bundle".write(to: real.appendingPathComponent("info.txt"), atomically: true, encoding: .utf8)
    try link(prompts.appendingPathComponent("docs"), to: "real")
    let agent = try Loader.load(path: try writePrompt(prompts, ref: "docs/info.txt"))
    XCTAssertEqual(agent.description, "in bundle")
  }
}
