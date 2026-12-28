// Draft: not yet run on an iPad.
import BackgroundTasks
import UIKit
import UserNotifications

/// Keeps rbxport's long jobs going after the person leaves the app, for as long as iPadOS allows.
///
/// The engine says when a job starts, how far it is and when it ends (`mobile/jobs.rs`). This file only talks
/// to iPadOS, and only on the main thread. All jobs share one system task, because iPadOS wakes and pauses
/// whole apps, never parts of them.
@MainActor
final class BackgroundJobs {
    /// Same numbers as in `mobile/jobs.rs`. The lowest one names the card that iPadOS shows.
    enum Kind: Int32 { case stick = 1, analysis = 2, link = 3 }

    /// Same numbers as in `mobile/jobs.rs`.
    enum Event: Int32 {
        /// No window of the app is visible any more. The page falls asleep within seconds.
        case left = 1
        case returned = 2
        /// iPadOS pauses the app in a few seconds.
        case timeIsUp = 3
        /// The person can use other apps now.
        case mayLeave = 4
        /// iPadOS gives no background time: ask the person to keep rbxport open.
        case mustStay = 5
        /// The engine answers with `rbx_job_update`.
        case howFar = 6
        /// Nothing runs any more, so it does not matter whether the person leaves.
        case allDone = 7
    }

    private struct Status { var title = "", detail = "", fraction = 0.0 }

    static let shared = BackgroundJobs()
    var onEvent: @MainActor (Event) -> Void = { _ in }

    private var jobs: [UInt64: Kind] = [:]
    private var status: [Kind: Status] = [:]
    private var systemTask: BGTask?
    private var asking = false
    private var timeIsUp = false
    /// Stick writes that wait for the person.
    private var held = 0
    private var grace = UIBackgroundTaskIdentifier.invalid
    private var ticker: Timer?

    /// What a system task is needed for. Not a stick write that waits for the person, and not LINK, which has no
    /// end and no progress. LINK runs along while another job keeps the app awake.
    private var work: [Kind] {
        let writing = jobs.values.filter { $0 == .stick }.count > held
        return (writing ? [.stick] : []) + (jobs.values.contains(.analysis) ? [.analysis] : [])
    }

    private init() {
        observe(UIApplication.didEnterBackgroundNotification) { $0.onEvent(.left) }
        observe(UIApplication.willEnterForegroundNotification) { $0.returned() }
        observe(UIApplication.didBecomeActiveNotification) {
            // The system may have switched the idle timer back on in the meantime.
            $0.keepScreenOn()
            // Not earlier: iPadOS refuses a task that is asked for before the app is in front.
            $0.askForTask()
        }
    }

    private func observe(_ name: Notification.Name, _ act: @escaping @MainActor (BackgroundJobs) -> Void) {
        NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { act(.shared) }
        }
    }

    // MARK: What the engine calls

    /// Right after the tap, while the app is on screen: iPadOS starts no new task once the app has left.
    func begin(_ id: UInt64, _ kind: Kind, title: String) {
        jobs[id] = kind
        status[kind] = Status(title: title)
        keepScreenOn()
        takeGrace()
        // One task is enough for all jobs. The page says something else as soon as a stick is among them.
        if systemTask == nil { askForTask() } else { onEvent(.mayLeave) }
        if kind == .stick {
            // iPadOS asks the person once and remembers the answer.
            UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { _, _ in }
        }
        guard ticker == nil else { return }
        let timer = Timer(timeInterval: 2, repeats: true) { _ in
            MainActor.assumeIsolated { BackgroundJobs.shared.tick() }
        }
        RunLoop.main.add(timer, forMode: .common)
        ticker = timer
    }

    func update(_ kind: Kind, fraction: Double, detail: String) {
        status[kind]?.fraction = min(max(fraction, 0), 1)
        status[kind]?.detail = detail
    }

    func end(_ id: UInt64) {
        guard let kind = jobs.removeValue(forKey: id) else { return }
        // After an error the reminder is still true.
        if kind == .stick, !jobs.values.contains(.stick), status[.stick]?.fraction == 1 { forgetReminder() }
        endTaskIfIdle(success: status[kind]?.fraction == 1)
        guard jobs.isEmpty else { return }
        onEvent(.allDone)
        keepScreenOn()
        ticker?.invalidate()
        ticker = nil
        dropGrace()
    }

    /// The engine holds a stick write until the person is back.
    func askToReturn() {
        guard UIApplication.shared.applicationState == .background else { return }
        held += 1
        remind()
        // Not a success: the stick still has its old library. The card must not say that it is ready.
        endTaskIfIdle(success: false)
    }

    private func remind() {
        let note = UNMutableNotificationContent()
        note.title = "The USB stick is not finished"
        note.body = "Leave it plugged in and open rbxport."
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "stick", content: note, trigger: nil))
    }

    private func forgetReminder() {
        UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: ["stick"])
    }

    // MARK: The system task, which people see as a card with a Stop button

    private func askForTask() {
        guard systemTask == nil, !asking, let kind = work.first, let now = status[kind],
              let app = Bundle.main.bundleIdentifier else { return }
        guard #available(iOS 26, *) else { return onEvent(.mustStay) }
        // A new identifier every time: registering one twice makes iPadOS close the app.
        let identifier = "\(app).work.\(UUID().uuidString)"
        asking = BGTaskScheduler.shared.register(forTaskWithIdentifier: identifier, using: .main) { task in
            MainActor.assumeIsolated { BackgroundJobs.shared.started(task) }
        }
        guard asking else { return onEvent(.mustStay) }
        let refused: @Sendable () -> Void = {
            DispatchQueue.main.async {
                BackgroundJobs.shared.asking = false
                BackgroundJobs.shared.onEvent(.mustStay)
            }
        }
        // Not on the main thread, as Apple asks for the iOS 27 call.
        DispatchQueue.global(qos: .userInitiated).async {
            let request = BGContinuedProcessingTaskRequest(identifier: identifier, title: now.title, subtitle: now.detail)
            // The default, `queue`, waits without saying so, and a waiting task never starts once the app has left.
            request.strategy = .fail
            #if compiler(>=6.4) // Xcode 27
            if #available(iOS 27, *) {
                BGTaskScheduler.shared.submitTaskRequest(request) { error in if error != nil { refused() } }
                return
            }
            #endif
            do { try BGTaskScheduler.shared.submit(request) } catch { refused() }
        }
    }

    private func started(_ task: BGTask) {
        asking = false
        // The job was quicker than iPadOS.
        guard #available(iOS 26, *), let running = task as? BGContinuedProcessingTask, !work.isEmpty else {
            return task.setTaskCompleted(success: true)
        }
        running.progress.totalUnitCount = 1_000_000
        // Called on a queue of iPadOS's own, when time is up and also when the person taps Stop. It cannot tell which.
        running.expirationHandler = { @Sendable in
            DispatchQueue.main.async { BackgroundJobs.shared.expired() }
        }
        systemTask = running
        tick()
        onEvent(.mayLeave)
    }

    private func endTaskIfIdle(success: Bool) {
        guard work.isEmpty, let task = systemTask else { return }
        systemTask = nil
        guard jobs.values.contains(.link), UIApplication.shared.applicationState == .background else {
            return task.setTaskCompleted(success: success)
        }
        // LINK ran along on this task. Without it iPadOS may pause the app at once, so the players hear of it first.
        onEvent(.timeIsUp)
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { task.setTaskCompleted(success: success) }
    }

    private func expired() {
        guard let task = systemTask else { return }
        systemTask = nil
        // On screen the app runs on without a task, and its own Cancel button is there.
        if UIApplication.shared.applicationState == .background { stopInTime() } else { onEvent(.mustStay) }
        // The engine stops at its next check, within a second or two. An app that does not answer is closed.
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { task.setTaskCompleted(success: false) }
    }

    // MARK: Every two seconds

    private func tick() {
        onEvent(.howFar)
        let app = UIApplication.shared
        // Without a task there are about 30 seconds after leaving. Sound lifts that limit, and this number shows it.
        if systemTask == nil, app.applicationState == .background, app.backgroundTimeRemaining < 12 { stopInTime() }

        guard #available(iOS 26, *), let task = systemTask as? BGContinuedProcessingTask,
              let first = work.first, let now = status[first] else { return }
        let progress = task.progress
        let real = work.reduce(0.0) { $0 + (status[$1]?.fraction ?? 0) } / Double(work.count)
        // iPadOS ends a task whose count stands still for about 30 seconds, and one large file can need longer on a
        // slow stick. So the count always moves a little. The text says what is really happening.
        progress.completedUnitCount = max(progress.completedUnitCount + 10, Int64(real * 950_000))
        if progress.completedUnitCount >= progress.totalUnitCount { progress.totalUnitCount += 1_000 }
        if task.title != now.title || task.subtitle != now.detail { task.updateTitle(now.title, subtitle: now.detail) }
    }

    private func stopInTime() {
        guard !timeIsUp else { return }
        timeIsUp = true
        onEvent(.timeIsUp)
        // Also when the write is in its last step, which the engine cannot hold.
        if jobs.values.contains(.stick) { remind() }
    }

    private func returned() {
        timeIsUp = false
        held = 0
        forgetReminder()
        if !jobs.isEmpty { takeGrace() }
        onEvent(.returned)
    }

    // MARK: The short extra time after leaving, and the screen

    private func takeGrace() {
        guard grace == .invalid else { return }
        grace = UIApplication.shared.beginBackgroundTask(withName: "rbxport jobs") {
            // Comes about 30 seconds after leaving, also while a system task keeps the app running. Stop nothing here.
            BackgroundJobs.shared.dropGrace()
        }
    }

    private func dropGrace() {
        guard grace != .invalid else { return }
        UIApplication.shared.endBackgroundTask(grace)
        grace = .invalid
    }

    private func keepScreenOn() { UIApplication.shared.isIdleTimerDisabled = !jobs.isEmpty }
}

// MARK: The functions the engine sees

@_cdecl("rbx_jobs_start")
public func rbxJobsStart(_ callback: @escaping @convention(c) (Int32) -> Void) {
    DispatchQueue.main.async { BackgroundJobs.shared.onEvent = { callback($0.rawValue) } }
}

@_cdecl("rbx_job_begin")
public func rbxJobBegin(_ id: UInt64, _ kind: Int32, _ title: UnsafePointer<CChar>) {
    let title = String(cString: title)
    guard let kind = BackgroundJobs.Kind(rawValue: kind) else { return }
    DispatchQueue.main.async { BackgroundJobs.shared.begin(id, kind, title: title) }
}

@_cdecl("rbx_job_update")
public func rbxJobUpdate(_ kind: Int32, _ fraction: Double, _ detail: UnsafePointer<CChar>) {
    let detail = String(cString: detail)
    guard let kind = BackgroundJobs.Kind(rawValue: kind) else { return }
    DispatchQueue.main.async { BackgroundJobs.shared.update(kind, fraction: fraction, detail: detail) }
}

@_cdecl("rbx_job_end")
public func rbxJobEnd(_ id: UInt64) {
    DispatchQueue.main.async { BackgroundJobs.shared.end(id) }
}

@_cdecl("rbx_ask_to_return")
public func rbxAskToReturn() {
    DispatchQueue.main.async { BackgroundJobs.shared.askToReturn() }
}
