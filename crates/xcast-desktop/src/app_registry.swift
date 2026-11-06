import Foundation

guard let workspaceClass = NSClassFromString("LSApplicationWorkspace") as? NSObject.Type else {
    exit(1)
}
let workspace = workspaceClass.perform(NSSelectorFromString("defaultWorkspace"))?.takeUnretainedValue()
let applications = workspace?.perform(NSSelectorFromString("allApplications"))?.takeUnretainedValue() as? [NSObject] ?? []
var result: [[String: String]] = []
for application in applications {
    guard let url = application.value(forKey: "bundleURL") as? NSURL,
          let path = url.path,
          path.hasSuffix(".app") else { continue }
    let fallback = ((path as NSString).deletingPathExtension as NSString).lastPathComponent
    let name = (application.value(forKey: "localizedName") as? String) ?? fallback
    var item = ["name": name, "path": path]
    if let bundleID = application.value(forKey: "applicationIdentifier") as? String,
       !bundleID.isEmpty {
        item["bundleId"] = bundleID
    }
    result.append(item)
}
let data = try JSONSerialization.data(withJSONObject: result, options: [])
FileHandle.standardOutput.write(data)
