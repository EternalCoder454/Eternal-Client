//! Small helpers. The platform-free ones live in `eternal-core`
//! (Eternal, 2026-12-15 crate split) and are re-exported here.

pub use eternal_core::util::*;

/// The Android app, for calls into its Java side (`open_url`). Replaced on
/// each `android_main`, since a recreated activity gets a new one.
#[cfg(target_os = "android")]
pub static ANDROID_APP: std::sync::RwLock<Option<crate::AndroidApp>> = std::sync::RwLock::new(None);

pub fn open_url(url: &str) {
    #[cfg(target_os = "android")]
    let opened = open_url_android(url).map_err(|e| e.to_string());
    #[cfg(target_os = "ios")]
    let opened = open_url_ios(url);
    #[cfg(not(mobile))]
    // Detached: `that` waits for `xdg-open` or `cmd /c start` to exit,
    // which can be seconds (or the browser's whole life) on the frame
    // thread.
    let opened = open::that_detached(url).map_err(|e| e.to_string());
    if let Err(e) = opened {
        tracing::warn!("Could not open {url:?}: {e}");
    }
}

/// Keeps `dir`, which holds only re-downloadable files, out of iCloud
/// backups; it's created if missing.
#[cfg(target_os = "ios")]
pub fn exclude_from_backup(dir: &std::path::Path) {
    use objc2_foundation::{NSNumber, NSString, NSURL, NSURLIsExcludedFromBackupKey};

    let _ = std::fs::create_dir_all(dir);
    let url = NSURL::fileURLWithPath(&NSString::from_str(&dir.to_string_lossy()));
    // SAFETY: the key's value is an `NSNumber` boolean, as Foundation expects.
    let excluded = unsafe {
        url.setResourceValue_forKey_error(
            Some(&NSNumber::new_bool(true)),
            NSURLIsExcludedFromBackupKey,
        )
    };
    if let Err(e) = excluded {
        tracing::warn!("Couldn't keep {} out of backups: {e}", dir.display());
    }
}

/// `[UIApplication.sharedApplication openURL:]`, which opens Safari; `open`
/// would spawn a process, which iOS doesn't allow.
#[cfg(target_os = "ios")]
fn open_url_ios(url: &str) -> Result<(), String> {
    use objc2_foundation::{MainThreadMarker, NSDictionary, NSString, NSURL};
    use objc2_ui_kit::UIApplication;

    let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
    let url = NSURL::URLWithString(&NSString::from_str(url)).ok_or("not a URL")?;
    let app = UIApplication::sharedApplication(mtm);
    // SAFETY: the options dictionary is empty and there's no completion block.
    unsafe { app.openURL_options_completionHandler(&url, &NSDictionary::new(), None) };
    Ok(())
}

/// `activity.startActivity(new Intent(ACTION_VIEW, Uri.parse(url)))`, as a
/// Custom Tab: the browser opens over the app, which stays in the foreground,
/// and Back returns to it. The session extra (a null binder) is all Custom
/// Tabs needs; androidx.browser's `CustomTabsIntent` only builds this intent.
#[cfg(target_os = "android")]
fn open_url_android(url: &str) -> jni::errors::Result<()> {
    use jni::objects::{JObject, JValue};
    use jni::{jni_sig, jni_str};

    let Some(app) = ANDROID_APP.read().ok().and_then(|app| app.clone()) else {
        return Ok(());
    };
    // SAFETY: android-activity's pointer is the process's JavaVM, alive while
    // the app runs.
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()) };
    vm.attach_current_thread(|env| {
        // SAFETY: the activity's global reference outlives this frame, and
        // `JObject` never deletes the reference it wraps.
        let activity = unsafe { JObject::from_raw(env, app.activity_as_ptr().cast()) };
        let url = env.new_string(url)?;
        let uri = env
            .call_static_method(
                jni_str!("android/net/Uri"),
                jni_str!("parse"),
                jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                &[JValue::Object(&url)],
            )?
            .l()?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent = env.new_object(
            jni_str!("android/content/Intent"),
            jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
            &[JValue::Object(&action), JValue::Object(&uri)],
        )?;
        let extras = env.new_object(jni_str!("android/os/Bundle"), jni_sig!("()V"), &[])?;
        let session = env.new_string("android.support.customtabs.extra.SESSION")?;
        env.call_method(
            &extras,
            jni_str!("putBinder"),
            jni_sig!("(Ljava/lang/String;Landroid/os/IBinder;)V"),
            &[JValue::Object(&session), JValue::Object(&JObject::null())],
        )?;
        env.call_method(
            &intent,
            jni_str!("putExtras"),
            jni_sig!("(Landroid/os/Bundle;)Landroid/content/Intent;"),
            &[JValue::Object(&extras)],
        )?;
        env.call_method(
            &activity,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    })
}
