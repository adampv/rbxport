// Draft: not yet run on an iPad.
import AVFAudio
import UIKit

/// What rbxport's sound needs from iPadOS. The engine side is `mobile/audio.rs`.
///
/// rbxport opens its output with the first track and keeps it running on silence between tracks. iPadOS stops
/// that output for a call, for another app's sound and when the app is suspended, and it may never say when
/// that is over. So this file waits for nothing: it says the sound is gone, the decks pause, and the next Play
/// opens a new output.
final class AudioSession {
    /// Same numbers as in `mobile/audio.rs`.
    private enum Event: Int32 { case soundTaken = 1, headphonesLeft = 2, leftApp = 3, returned = 4 }

    static let shared = AudioSession()
    private let session = AVAudioSession.sharedInstance()
    /// The engine's locks are never waited for on the main thread.
    private let queue = DispatchQueue(label: "rbxport.sound")

    private init() {
        setCategory()
        observe(AVAudioSession.interruptionNotification) { sound, info in
            let raw = info[AVAudioSessionInterruptionTypeKey] as? UInt ?? 0
            guard AVAudioSession.InterruptionType(rawValue: raw) == .began else { return }
            sound.tell(.soundTaken)
        }
        observe(AVAudioSession.routeChangeNotification) { sound, info in
            let raw = info[AVAudioSessionRouteChangeReasonKey] as? UInt ?? 0
            guard AVAudioSession.RouteChangeReason(rawValue: raw) == .oldDeviceUnavailable else { return }
            // Music must not go on through the speaker when headphones are pulled out.
            sound.tell(.headphonesLeft)
        }
        observe(AVAudioSession.mediaServicesWereResetNotification) { sound, _ in
            sound.setCategory()
            sound.tell(.soundTaken)
        }
        observe(UIApplication.didEnterBackgroundNotification) { sound, _ in sound.tell(.leftApp) }
        observe(UIApplication.willEnterForegroundNotification) { sound, _ in sound.tell(.returned) }
    }

    /// Heard in Silent mode, unlike Apple's default. Set at start and not in `open`, because a change of category
    /// under a running output makes the engine throw that output away. Other apps keep playing until `open`.
    private func setCategory() {
        try? session.setCategory(.playback, mode: .default)
    }

    private func observe(_ name: Notification.Name, _ act: @escaping (AudioSession, [AnyHashable: Any]) -> Void) {
        NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { [unowned self] note in
            act(self, note.userInfo ?? [:])
        }
    }

    private func tell(_ event: Event) {
        queue.async { rbx_ipad_audio_event(event.rawValue) }
    }

    /// Right before the engine opens its output. Other apps fall silent here. Fails during a call.
    fileprivate func open() throws {
        try session.setActive(true)
    }

    /// Right after the engine let go of its output, so other apps can go on. Apple reports "busy" when the output
    /// is still closing, and deactivates all the same.
    fileprivate func close() {
        try? session.setActive(false, options: .notifyOthersOnDeactivation)
    }
}

/// In `mobile/audio.rs`.
@_silgen_name("rbx_ipad_audio_event")
private func rbx_ipad_audio_event(_ kind: Int32)

// Called by `mobile/audio.rs`. They are `public` because Xcode 27 hides them from Rust otherwise.

@_cdecl("rbx_ipad_audio_install")
public func rbxIpadAudioInstall() {
    _ = AudioSession.shared
}

/// 0, or Apple's error code.
@_cdecl("rbx_ipad_audio_open")
public func rbxIpadAudioOpen() -> Int32 {
    do {
        try AudioSession.shared.open()
        return 0
    } catch {
        return Int32(truncatingIfNeeded: (error as NSError).code)
    }
}

@_cdecl("rbx_ipad_audio_close")
public func rbxIpadAudioClose() {
    AudioSession.shared.close()
}
