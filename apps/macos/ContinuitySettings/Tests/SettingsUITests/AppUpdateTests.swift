import XCTest
@testable import SettingsUI

/// Noticing that the app was updated under its open window.
final class AppUpdateTests: XCTestCase {
    private var directory: URL!

    override func setUpWithError() throws {
        directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory.appendingPathComponent("Contents"), withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try FileManager.default.removeItem(at: directory)
    }

    func testAReplacedProgramIsNoticedButAMissingOneIsNot() throws {
        let program = directory.appendingPathComponent("program")
        try Data("old".utf8).write(to: program)
        let update = AppUpdate(executable: program)
        XCTAssertFalse(update.replaced)

        let new = directory.appendingPathComponent("new")
        try Data("new".utf8).write(to: new)
        try FileManager.default.removeItem(at: program)
        XCTAssertFalse(update.replaced, "halfway through an update")
        try FileManager.default.moveItem(at: new, to: program)
        XCTAssertTrue(update.replaced)
    }

    func testOutsideAnAppNothingIsEverReplaced() {
        XCTAssertFalse(AppUpdate(executable: nil).replaced)
    }

    func testReadsTheVersionOnDisk() throws {
        let plist = try PropertyListSerialization.data(fromPropertyList: ["CFBundleShortVersionString": "1.2.3"], format: .xml, options: 0)
        try plist.write(to: directory.appendingPathComponent("Contents/Info.plist"))
        XCTAssertEqual(AppUpdate.versionOnDisk(directory), "1.2.3")
        XCTAssertNil(AppUpdate.versionOnDisk(directory.appendingPathComponent("missing")))
    }
}
