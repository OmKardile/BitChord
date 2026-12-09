# Android shell (APK)

`bitchord-backend` cross-compiles to Android (aarch64/armv7, verified with
NDK r30). This module packages that binary with a WebView shell:

1. `cargo build -p bitchord-backend --target aarch64-linux-android`
2. `cp target/aarch64-linux-android/debug/bitchord-backend android/app/src/main/assets/bitchord-backend-arm`
3. Build the APK (SDK 34+):

```bash
cd android
aapt package -f -m -J app/src/main/java \
  -S app/src/main/res -M app/src/main/AndroidManifest.xml \
  -I $ANDROID_HOME/platforms/android-34/android.jar
javac -classpath $ANDROID_HOME/platforms/android-34/android.jar \
  -d obj app/src/main/java/com/music/bitchord/*.java
aapt package -f -M app/src/main/AndroidManifest.xml -S app/src/main/res \
  -A app/src/main/assets -I $ANDROID_HOME/platforms/android-34/android.jar -F app.unsigned.apf
# d8/dx to dex, then apkbuilder + zipalign + apksigner
d8 --lib $ANDROID_HOME/platforms/android-34/android.jar --output . obj/com/music/bitchord/*.class
zip -j app-unsigned.apk classes.dex
zipalign -f 4 app-unsigned.apk app-aligned.apk
apksigner sign --ks ~/.android/debug.keystore --out BitChord.apk app-aligned.apk
```

This is a **server-on-device shell**, like Termux ships binaries — not a
native-egui port. The native UI path (native-activity or a Compose shell
over JNI) is documented in docs/ANDROID.md.
