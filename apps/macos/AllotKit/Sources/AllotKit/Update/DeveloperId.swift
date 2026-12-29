import Foundation
import Security

/// The Developer ID signature of a release. Builds from source, CI's and the releases before
/// signing began are signed ad hoc and have none.
enum DeveloperId {
    /// The code requirement only an app signed with a Developer ID Application certificate of
    /// `team` meets: Apple's root, its Developer ID intermediate, and that team's certificate.
    static func requirement(team: String) -> String {
        "anchor apple generic"
            + " and certificate 1[field.1.2.840.113635.100.6.2.6] exists"
            + " and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
            + " and certificate leaf[subject.OU] = \"\(team)\""
    }

    /// The team whose Developer ID signed the running process, else `nil`, as for an ad hoc or
    /// an Apple Development signature.
    static func runningTeam() -> String? {
        var code: SecCode?
        var onDisk: SecStaticCode?
        var information: CFDictionary?
        guard SecCodeCopySelf([], &code) == errSecSuccess, let code,
              SecCodeCopyStaticCode(code, [], &onDisk) == errSecSuccess, let onDisk,
              SecCodeCopySigningInformation(
                  onDisk, SecCSFlags(rawValue: kSecCSSigningInformation), &information)
                == errSecSuccess,
              let team = (information as? [String: Any])?[kSecCodeInfoTeamIdentifier as String]
                as? String
        else {
            return nil
        }
        var required: SecRequirement?
        guard SecRequirementCreateWithString(requirement(team: team) as CFString, [], &required)
                == errSecSuccess,
              let required,
              SecCodeCheckValidity(code, [], required) == errSecSuccess
        else {
            return nil
        }
        return team
    }
}
