//! Mitteilungen zu Fristen. macOS plant sie vor, deshalb erscheinen sie auch, wenn DocZilla nicht läuft.
use doczilla_core::engine::bills::Reminder;
use std::sync::Mutex;

/// Datei aus einer angeklickten Mitteilung, bis die Oberfläche sie abholt
pub static CLICKED: Mutex<Option<i64>> = Mutex::new(None);

/// frist-17-3 -> 17
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn file_of(key: &str) -> Option<i64> { key.strip_prefix("frist-")?.split('-').next()?.parse().ok() }

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, AnyThread};
    use objc2_foundation::{NSDateComponents, NSError, NSString};
    use objc2_user_notifications::*;
    use std::ptr::NonNull;
    use std::sync::mpsc::channel;
    use std::sync::OnceLock;
    use std::time::Duration;

    static ON_CLICK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

    define_class!(
        // SAFETY: NSObject stellt keine Bedingungen, und die Klasse hat kein Drop.
        #[unsafe(super(NSObject))]
        #[name = "DocZillaMitteilungen"]
        struct Listener;

        unsafe impl NSObjectProtocol for Listener {}

        unsafe impl UNUserNotificationCenterDelegate for Listener {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn present(&self, _center: &UNUserNotificationCenter, _notification: &UNNotification, done: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
                done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
            }

            #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
            fn clicked(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &block2::DynBlock<dyn Fn()>) {
                *CLICKED.lock().unwrap() = file_of(&response.notification().request().identifier().to_string());
                if let Some(work) = ON_CLICK.get() { work(); }
                done.call(());
            }
        }
    );

    /// Muss beim Start laufen, damit auch der Klick ankommt, der die App erst öffnet.
    pub fn listen(on_click: Box<dyn Fn() + Send + Sync>) {
        let _ = ON_CLICK.set(on_click);
        let listener: Retained<Listener> = unsafe { msg_send![Listener::alloc(), init] };
        UNUserNotificationCenter::currentNotificationCenter().setDelegate(Some(ProtocolObject::from_ref(&*listener)));
        // Die Zentrale hält ihn nur schwach. Er lebt, solange die App läuft.
        std::mem::forget(listener);
    }

    pub fn status() -> &'static str {
        let (send, receive) = channel();
        let block = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: macOS übergibt ein gültiges Objekt für die Dauer des Aufrufs.
            let _ = send.send(unsafe { settings.as_ref() }.authorizationStatus());
        });
        UNUserNotificationCenter::currentNotificationCenter().getNotificationSettingsWithCompletionHandler(&block);
        match receive.recv_timeout(Duration::from_secs(5)) {
            Ok(UNAuthorizationStatus::NotDetermined) => "offen",
            Ok(UNAuthorizationStatus::Denied) => "abgelehnt",
            Ok(_) => "erlaubt",
            Err(_) => "unbekannt",
        }
    }

    /// Fragt nach Erlaubnis. macOS zeigt die Frage nur beim ersten Mal.
    pub fn ask() -> bool {
        let (send, receive) = channel();
        let block = RcBlock::new(move |granted: Bool, _error: *mut NSError| { let _ = send.send(granted.as_bool()); });
        UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &block);
        receive.recv_timeout(Duration::from_secs(300)).unwrap_or(false)
    }

    fn add(key: &str, title: &str, text: &str, trigger: &UNNotificationTrigger) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(title));
        content.setBody(&NSString::from_str(text));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(key), &content, Some(trigger));
        UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
    }

    pub fn plan(list: &[Reminder]) {
        UNUserNotificationCenter::currentNotificationCenter().removeAllPendingNotificationRequests();
        for entry in list {
            // 2026-12-24T09:00
            let numbers: Vec<isize> = entry.at.split(['-', 'T', ':']).filter_map(|part| part.parse().ok()).collect();
            let [year, month, day, hour, minute] = numbers[..] else { continue };
            let at = NSDateComponents::new();
            at.setYear(year);
            at.setMonth(month);
            at.setDay(day);
            at.setHour(hour);
            at.setMinute(minute);
            add(&entry.key, &entry.title, &entry.text, &UNCalendarNotificationTrigger::triggerWithDateMatchingComponents_repeats(&at, false));
        }
    }

    pub fn test() {
        add("test", "DocZilla erinnert dich", "So sehen Mitteilungen zu Fristen aus.", &UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(1.0, false));
    }
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::Reminder;
    pub fn listen(_: Box<dyn Fn() + Send + Sync>) {}
    pub fn status() -> &'static str { "unbekannt" }
    pub fn ask() -> bool { false }
    pub fn plan(_: &[Reminder]) {}
    pub fn test() {}
}

/// Außerhalb eines App-Pakets bricht macOS beim Zugriff auf Mitteilungen ab. Testdatenbanken sollen nichts planen.
pub fn available(test_data: bool) -> bool {
    cfg!(target_os = "macos") && crate::update::bundle().is_some() && (!test_data || std::env::var_os("DOCZILLA_MITTEILUNGEN").is_some())
}

/// Gleicht die geplanten Mitteilungen mit den Fristen ab. Um Erlaubnis bittet DocZilla erst, wenn es eine Frist gibt.
pub fn sync(list: &[Reminder]) {
    if !list.is_empty() && status() == "offen" { system::ask(); }
    system::plan(list);
}

pub use system::{ask, listen, status, test};

#[cfg(test)]
mod tests {
    #[test]
    fn kennung() {
        assert_eq!(super::file_of("frist-17-3"), Some(17));
        assert_eq!(super::file_of("test"), None);
    }
}
