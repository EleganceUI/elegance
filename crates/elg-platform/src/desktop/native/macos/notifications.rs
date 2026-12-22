//! Notifications, through the UserNotifications framework (`UNUserNotificationCenter`), called through the runtime
//! of Objective-C: the framework is linked here, and its classes are looked up by name.
//!
//! macOS gives notifications only to an app in a bundle, with an identifier: the center of a program that is not in
//! one raises an exception, so it is not asked for, and the notification is not shown (with a warning in the log).
//! Permission is asked for with each notification, which asks the person the first time only, and the notification is
//! added once it is given. A notification that is followed has a category that tells this when it is dismissed as
//! well as when it is clicked; a delegate of the center hears both, and has notifications shown while the app is in
//! front, which macOS does not do by itself.

use crate::desktop::{Done, NotificationOutcome, NotificationRequest};
use block2::{Block, RcBlock};
use elg_core::log_warning;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSSet, NSString};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Once, OnceLock};

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

/// `UNAuthorizationOptionBadge | Sound | Alert`.
const AUTHORIZATION: usize = 0b111;
/// `UNNotificationPresentationOptionSound | List | Banner`: how a notification is shown while the app is in front.
const PRESENTATION: usize = (1 << 1) | (1 << 3) | (1 << 4);
/// `UNNotificationCategoryOptionCustomDismissAction`: the delegate is told of a dismissal too.
const TELL_DISMISSAL: usize = 1;
const FOLLOWED: &str = "elegance.followed";
const DISMISSED: &str = "com.apple.UNNotificationDismissActionIdentifier";

/// The notifications that are followed, by their identifier, until they are clicked or dismissed.
static PENDING: OnceLock<Mutex<HashMap<String, Done<NotificationOutcome>>>> = OnceLock::new();
static NEXT: AtomicU64 = AtomicU64::new(1);

fn pending() -> &'static Mutex<HashMap<String, Done<NotificationOutcome>>> {
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

define_class!(
    // SAFETY: NSObject has no rules for a subclass, and this has no `Drop`. The center calls it on a queue of its own.
    #[unsafe(super(NSObject))]
    #[name = "ElgNotificationDelegate"]
    struct Delegate;

    impl Delegate {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn received(&self, _center: &AnyObject, response: &AnyObject, handler: &Block<dyn Fn()>) {
            told(response);
            handler.call(());
        }

        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn presenting(&self, _center: &AnyObject, _notification: &AnyObject, handler: &Block<dyn Fn(usize)>) {
            handler.call((PRESENTATION,));
        }
    }

    unsafe impl NSObjectProtocol for Delegate {}
);

/// What became of a notification, as the center's response says.
fn told(response: &AnyObject) {
    // SAFETY: the properties of a UNNotificationResponse, its notification and its request, as the framework has them.
    let (identifier, action) = unsafe {
        let notification: Option<Retained<AnyObject>> = msg_send![response, notification];
        let request: Option<Retained<AnyObject>> =
            notification.and_then(|notification| msg_send![&notification, request]);
        let identifier: Option<Retained<NSString>> =
            request.and_then(|request| msg_send![&request, identifier]);
        let action: Option<Retained<NSString>> = msg_send![response, actionIdentifier];

        (identifier, action)
    };
    let Some(identifier) = identifier else {
        return;
    };
    let outcome = if action.is_some_and(|action| action.to_string() == DISMISSED) {
        NotificationOutcome::Dismissed
    } else {
        NotificationOutcome::Clicked
    };
    let done = pending()
        .lock()
        .ok()
        .and_then(|mut pending| pending.remove(&identifier.to_string()));

    if let Some(done) = done {
        done(outcome);
    }
}

/// The center of the app, which has the delegate and the category of followed notifications; none for a program
/// that is not in a bundle.
fn center() -> Option<Retained<AnyObject>> {
    static NOT_BUNDLED: Once = Once::new();

    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        NOT_BUNDLED.call_once(|| {
            log_warning("desktop: macOS shows notifications of an app in a bundle (a .app with an identifier) only");
        });

        return None;
    }

    let class = AnyClass::get(c"UNUserNotificationCenter")?;
    // SAFETY: the class method of the framework, for a program in a bundle.
    let center: Option<Retained<AnyObject>> =
        unsafe { msg_send![class, currentNotificationCenter] };
    let center = center?;

    set_up(&center);

    Some(center)
}

/// Gives the center the delegate, and the category of notifications that are followed, once.
fn set_up(center: &AnyObject) {
    static DELEGATE: OnceLock<usize> = OnceLock::new();

    DELEGATE.get_or_init(|| {
        let delegate: Retained<Delegate> = {
            let this = Delegate::alloc().set_ivars(());

            // SAFETY: `init` of NSObject, on an object of a subclass that adds nothing to set up.
            unsafe { msg_send![super(this), init] }
        };

        // SAFETY: the center's properties and the class method of a category, as the framework has them. The center
        // does not keep its delegate: it is kept for as long as the process lives.
        unsafe {
            let _: () = msg_send![center, setDelegate: &*delegate];

            if let Some(class) = AnyClass::get(c"UNNotificationCategory") {
                let none: Retained<NSArray<AnyObject>> = NSArray::new();
                let category: Option<Retained<AnyObject>> = msg_send![
                    class,
                    categoryWithIdentifier: &*NSString::from_str(FOLLOWED),
                    actions: &*none,
                    intentIdentifiers: &*none,
                    options: TELL_DISMISSAL
                ];

                if let Some(category) = category {
                    let categories = NSSet::from_retained_slice(&[category]);
                    let _: () = msg_send![center, setNotificationCategories: &*categories];
                }
            }
        }

        Retained::into_raw(delegate) as usize
    });
}

pub(super) fn end_session() {
    if let Some(map) = PENDING.get()
        && let Ok(mut pending) = map.lock()
    {
        pending.clear();
    }
}

pub(super) fn show(request: NotificationRequest, done: Option<Done<NotificationOutcome>>) {
    let Some(center) = center() else {
        return;
    };
    let (Some(content_class), Some(request_class)) = (
        AnyClass::get(c"UNMutableNotificationContent"),
        AnyClass::get(c"UNNotificationRequest"),
    ) else {
        return;
    };
    let identifier = format!("elegance-{}", NEXT.fetch_add(1, Ordering::Relaxed));

    // SAFETY: the classes and properties of the framework, as it has them.
    let notification: Option<Retained<AnyObject>> = unsafe {
        let content: Retained<AnyObject> = msg_send![content_class, new];
        let _: () = msg_send![&content, setTitle: &*NSString::from_str(&request.title)];
        let _: () = msg_send![&content, setBody: &*NSString::from_str(&request.body)];

        if done.is_some() {
            let _: () = msg_send![&content, setCategoryIdentifier: &*NSString::from_str(FOLLOWED)];
        }

        let trigger: Option<&AnyObject> = None;

        msg_send![
            request_class,
            requestWithIdentifier: &*NSString::from_str(&identifier),
            content: &*content,
            trigger: trigger
        ]
    };
    let Some(notification) = notification else {
        return;
    };

    if let (Some(done), Ok(mut pending)) = (done, pending().lock()) {
        pending.insert(identifier.clone(), done);
    }

    let added = center.clone();
    let asked = RcBlock::new(move |granted: Bool, _error: *mut AnyObject| {
        if !granted.as_bool() {
            if let Ok(mut pending) = pending().lock() {
                pending.remove(&identifier);
            }
            log_warning(
                "desktop: notifications are not allowed for this app (System Settings > Notifications)",
            );

            return;
        }

        let failed_id = identifier.clone();
        let finished = RcBlock::new(move |error: *mut AnyObject| {
            if !error.is_null() {
                if let Ok(mut pending) = pending().lock() {
                    pending.remove(&failed_id);
                }
                log_warning("desktop: can't deliver a notification");
            }
        });

        // SAFETY: the center's method, with the request that was made for it.
        unsafe {
            let _: () = msg_send![&added, addNotificationRequest: &*notification, withCompletionHandler: &*finished];
        }
    });

    // SAFETY: the center's method; it keeps the block until it calls it.
    unsafe {
        let _: () = msg_send![&center, requestAuthorizationWithOptions: AUTHORIZATION, completionHandler: &*asked];
    }
}
