// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "rbl-ipad",
    platforms: [.iOS("16.4")],
    products: [.library(name: "rbl-ipad", type: .static, targets: ["rbl-ipad"])],
    targets: [.target(name: "rbl-ipad", path: "Sources")]
)
