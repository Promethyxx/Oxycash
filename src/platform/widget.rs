// oxycash-rs - widget.rs
// Android home-screen widget: pushes the current calendar month balance via JNI.
use crate::error::Error;
use std::sync::Mutex;

use jni::objects::{JObject, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};

const PROVIDER_CLASS: &str = "android.appwidget.AppWidgetProvider";
const FLAG_UPDATE_CURRENT: i32 = 0x0800_0000;
const FLAG_IMMUTABLE: i32 = 0x0400_0000;

#[derive(Clone, PartialEq)]
pub struct WidgetData {
    pub title: String,
    pub bank_label: String,
    pub bank: String,
    pub cash_label: String,
    pub cash: String,
    pub total_label: String,
    pub total: String,
    pub total_color: u32,
}

static LAST: Mutex<Option<WidgetData>> = Mutex::new(None);

pub fn update(data: WidgetData) -> Result<(), Error> {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref() == Some(&data) {
        return Ok(());
    }
    match push(&data) {
        Ok(true) => {
            *last = Some(data);
            Ok(())
        }
        Ok(false) => Err("layout widget_balance not found".into()),
        Err(jni::errors::Error::CaughtJavaException { name, msg, .. }) => {
            Err(Error::Message(format!("{name}: {msg}")))
        }
        Err(e) => Err(Error::Message(e.to_string())),
    }
}

fn push(d: &WidgetData) -> jni::errors::Result<bool> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) };
    vm.attach_current_thread(|env| {
        let context = unsafe { JObject::from_raw(env, ctx.context().cast()) };

        let pkg = env
            .call_method(&context, jni_str!("getPackageName"), jni_sig!("()Ljava/lang/String;"), &[])?
            .l()?;
        let res = env
            .call_method(&context, jni_str!("getResources"), jni_sig!("()Landroid/content/res/Resources;"), &[])?
            .l()?;

        let layout = res_id(env, &res, &pkg, "widget_balance", "layout")?;
        if layout == 0 {
            return Ok(false);
        }

        let views = env.new_object(
            jni_str!("android/widget/RemoteViews"),
            jni_sig!("(Ljava/lang/String;I)V"),
            &[JValue::Object(&pkg), JValue::Int(layout)],
        )?;

        let texts = [
            ("widget_title",       d.title.as_str()),
            ("widget_bank_label",  d.bank_label.as_str()),
            ("widget_bank",        d.bank.as_str()),
            ("widget_cash_label",  d.cash_label.as_str()),
            ("widget_cash",        d.cash.as_str()),
            ("widget_total_label", d.total_label.as_str()),
            ("widget_total",       d.total.as_str()),
        ];
        for (name, text) in texts {
            let id = res_id(env, &res, &pkg, name, "id")?;
            let s = env.new_string(text)?;
            env.call_method(
                &views,
                jni_str!("setTextViewText"),
                jni_sig!("(ILjava/lang/CharSequence;)V"),
                &[JValue::Int(id), JValue::Object(&s)],
            )?;
        }

        let total_id = res_id(env, &res, &pkg, "widget_total", "id")?;
        env.call_method(
            &views,
            jni_str!("setTextColor"),
            jni_sig!("(II)V"),
            &[JValue::Int(total_id), JValue::Int(d.total_color as i32)],
        )?;

        let pm = env
            .call_method(&context, jni_str!("getPackageManager"), jni_sig!("()Landroid/content/pm/PackageManager;"), &[])?
            .l()?;
        let intent = env
            .call_method(
                &pm,
                jni_str!("getLaunchIntentForPackage"),
                jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
                &[JValue::Object(&pkg)],
            )?
            .l()?;
        if !intent.is_null() {
            let pending = env
                .call_static_method(
                    jni_str!("android/app/PendingIntent"),
                    jni_str!("getActivity"),
                    jni_sig!("(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;"),
                    &[
                        JValue::Object(&context),
                        JValue::Int(0),
                        JValue::Object(&intent),
                        JValue::Int(FLAG_UPDATE_CURRENT | FLAG_IMMUTABLE),
                    ],
                )?
                .l()?;
            let root_id = res_id(env, &res, &pkg, "widget_root", "id")?;
            env.call_method(
                &views,
                jni_str!("setOnClickPendingIntent"),
                jni_sig!("(ILandroid/app/PendingIntent;)V"),
                &[JValue::Int(root_id), JValue::Object(&pending)],
            )?;
        }

        let manager = env
            .call_static_method(
                jni_str!("android/appwidget/AppWidgetManager"),
                jni_str!("getInstance"),
                jni_sig!("(Landroid/content/Context;)Landroid/appwidget/AppWidgetManager;"),
                &[JValue::Object(&context)],
            )?
            .l()?;
        let cls = env.new_string(PROVIDER_CLASS)?;
        let component = env.new_object(
            jni_str!("android/content/ComponentName"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
            &[JValue::Object(&pkg), JValue::Object(&cls)],
        )?;
        env.call_method(
            &manager,
            jni_str!("updateAppWidget"),
            jni_sig!("(Landroid/content/ComponentName;Landroid/widget/RemoteViews;)V"),
            &[JValue::Object(&component), JValue::Object(&views)],
        )?;
        Ok(true)
    })
}

fn res_id(
    env: &mut Env,
    res: &JObject,
    pkg: &JObject,
    name: &str,
    kind: &str,
) -> jni::errors::Result<i32> {
    let name = env.new_string(name)?;
    let kind = env.new_string(kind)?;
    env.call_method(
        res,
        jni_str!("getIdentifier"),
        jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I"),
        &[
            JValue::Object(&name),
            JValue::Object(&kind),
            JValue::Object(pkg),
        ],
    )?
    .i()
}
