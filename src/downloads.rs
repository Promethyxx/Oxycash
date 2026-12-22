// Writes into the public Download/Oxycash folder, which outlives an uninstall.
use crate::error::Error;
use jni::objects::{JObject, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};

pub const FOLDER: &str = "Download/Oxycash";

pub fn save(name: &str, mime: &str, bytes: &[u8]) -> Result<(), Error> {
    let ctx = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) };
    vm.attach_current_thread(|env| {
        let context = unsafe { JObject::from_raw(env, ctx.context().cast()) };
        write(env, &context, name, mime, bytes)
    })
    .map_err(|e: jni::errors::Error| {
        Error::Message(match e {
            jni::errors::Error::CaughtJavaException { name, msg, .. } => format!("{name}: {msg}"),
            e => e.to_string(),
        })
    })
}

fn put(env: &mut Env, values: &JObject, key: &str, value: &str) -> jni::errors::Result<()> {
    let key = env.new_string(key)?;
    let value = env.new_string(value)?;
    env.call_method(
        values,
        jni_str!("put"),
        jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
        &[JValue::Object(&key), JValue::Object(&value)],
    )?;
    Ok(())
}

fn write(
    env: &mut Env,
    context: &JObject,
    name: &str,
    mime: &str,
    bytes: &[u8],
) -> jni::errors::Result<()> {
    let resolver = env
        .call_method(
            context,
            jni_str!("getContentResolver"),
            jni_sig!("()Landroid/content/ContentResolver;"),
            &[],
        )?
        .l()?;
    let values = env.new_object(
        jni_str!("android/content/ContentValues"),
        jni_sig!("()V"),
        &[],
    )?;
    put(env, &values, "_display_name", name)?;
    put(env, &values, "mime_type", mime)?;
    put(env, &values, "relative_path", FOLDER)?;

    let collection = env
        .get_static_field(
            jni_str!("android/provider/MediaStore$Downloads"),
            jni_str!("EXTERNAL_CONTENT_URI"),
            jni_sig!("Landroid/net/Uri;"),
        )?
        .l()?;
    let uri = env
        .call_method(
            &resolver,
            jni_str!("insert"),
            jni_sig!("(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;"),
            &[JValue::Object(&collection), JValue::Object(&values)],
        )?
        .l()?;
    if uri.is_null() {
        return Err(jni::errors::Error::NullPtr("MediaStore insert"));
    }
    let stream = env
        .call_method(
            &resolver,
            jni_str!("openOutputStream"),
            jni_sig!("(Landroid/net/Uri;)Ljava/io/OutputStream;"),
            &[JValue::Object(&uri)],
        )?
        .l()?;
    let data = env.byte_array_from_slice(bytes)?;
    env.call_method(
        &stream,
        jni_str!("write"),
        jni_sig!("([B)V"),
        &[JValue::Object(&data)],
    )?;
    env.call_method(&stream, jni_str!("close"), jni_sig!("()V"), &[])?;
    Ok(())
}
