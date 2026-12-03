package com.carriez.flutter_hbb

import android.app.Activity
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.util.Log
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import java.io.File
import java.security.MessageDigest
import kotlin.concurrent.thread

/**
 * BELAWO: platform half of the Android update notice (flutter/lib/mobile/belawo_android_update.dart).
 *
 * The manifest, the download and every decision live in Rust (src/belawo_update/android.rs,
 * libs/belawo_update_core). This class only does what needs the Android API:
 *  - tell Dart the installed versionCode, the device ABIs and the private download directory,
 *  - read package name, versionCode and signing certificates of an APK file and of the installed app,
 *  - hand a verified APK to the system installer (PackageInstaller session, the user confirms),
 *  - open the "install unknown apps" settings page for this app.
 * Dart calls `install` only after Rust approved the file.
 */
internal class ApkUpdater(private val activity: Activity) {
    private val logTag = "mApkUpdater"

    fun handle(call: MethodCall, result: MethodChannel.Result): Boolean {
        when (call.method) {
            "belawo_update_info" -> result.success(info())
            "belawo_update_signers" -> signers(call.argument<String>("path"), result)
            "belawo_update_install" -> install(call.argument<String>("path"), result)
            "belawo_update_install_settings" -> openInstallSettings(result)
            else -> return false
        }
        return true
    }

    private val updateDir: File
        get() = File(activity.cacheDir, UPDATE_DIR_NAME)

    private fun info(): Map<String, Any> = mapOf(
        "versionCode" to installedPackageInfo().versionCodeLong(),
        "abis" to Build.SUPPORTED_ABIS.toList(),
        "updateDir" to updateDir.path,
        "canInstall" to canInstall()
    )

    private fun canInstall(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.O ||
            activity.packageManager.canRequestPackageInstalls()

    private fun installedPackageInfo(): PackageInfo =
        activity.packageManager.getPackageInfo(activity.packageName, signatureFlags())

    @Suppress("DEPRECATION")
    private fun signatureFlags(): Int =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) PackageManager.GET_SIGNING_CERTIFICATES
        else PackageManager.GET_SIGNATURES

    @Suppress("DEPRECATION")
    private fun PackageInfo.versionCodeLong(): Long =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) longVersionCode else versionCode.toLong()

    /** Upper-case hex SHA-256 of each current signing certificate (DER), the format of the manifest. */
    @Suppress("DEPRECATION")
    private fun PackageInfo.signerDigests(): List<String> {
        val certificates = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            signingInfo?.apkContentsSigners
        } else {
            signatures
        }
        return certificates.orEmpty().map { sha256Hex(it.toByteArray()) }
    }

    private fun sha256Hex(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes)
            .joinToString("") { "%02X".format(it) }

    /** Only files directly inside the private update directory are ever read or installed. */
    private fun updateFile(path: String?): File? {
        if (path == null) return null
        val file = runCatching { File(path).canonicalFile }.getOrNull() ?: return null
        val dir = runCatching { updateDir.canonicalFile }.getOrNull() ?: return null
        return file.takeIf { it.isFile && it.parentFile == dir }
    }

    private fun signers(path: String?, result: MethodChannel.Result) {
        val file = updateFile(path)
        if (file == null) {
            result.error("invalid_path", "The update file is outside the update directory", null)
            return
        }
        thread {
            try {
                val apk = activity.packageManager.getPackageArchiveInfo(file.path, signatureFlags())
                    ?: throw IllegalStateException("The update file is not a readable APK")
                val installed = installedPackageInfo()
                val reply = mapOf(
                    "apkPackage" to apk.packageName,
                    "apkVersionCode" to apk.versionCodeLong(),
                    "apkSigners" to apk.signerDigests(),
                    "installedVersionCode" to installed.versionCodeLong(),
                    "installedSigners" to installed.signerDigests()
                )
                activity.runOnUiThread { result.success(reply) }
            } catch (e: Exception) {
                Log.e(logTag, "Failed to read APK identity", e)
                activity.runOnUiThread { result.error("signers_failed", e.message, null) }
            }
        }
    }

    private fun install(path: String?, result: MethodChannel.Result) {
        val file = updateFile(path)
        if (file == null) {
            result.error("invalid_path", "The update file is outside the update directory", null)
            return
        }
        if (!canInstall()) {
            result.error("install_permission", "Installing unknown apps is not allowed", null)
            return
        }
        thread {
            try {
                commitSession(file)
                activity.runOnUiThread { result.success(true) }
            } catch (e: Exception) {
                Log.e(logTag, "Failed to start the installation", e)
                activity.runOnUiThread { result.error("install_failed", e.message, null) }
            }
        }
    }

    private fun commitSession(file: File) {
        val installer = activity.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
            .apply { setAppPackageName(activity.packageName) }
        val sessionId = installer.createSession(params)
        try {
            installer.openSession(sessionId).use { session ->
                file.inputStream().use { input ->
                    session.openWrite("belawo-desk.apk", 0, file.length()).use { output ->
                        input.copyTo(output)
                        session.fsync(output)
                    }
                }
                val intent = Intent(activity, ApkInstallResultReceiver::class.java)
                    .setAction(ApkInstallResultReceiver.ACTION)
                // The system adds the status extras, so the PendingIntent must be mutable (API 31+).
                val mutableFlag =
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
                val flags = PendingIntent.FLAG_UPDATE_CURRENT or mutableFlag
                val pending = PendingIntent.getBroadcast(activity, sessionId, intent, flags)
                session.commit(pending.intentSender)
            }
        } catch (e: Exception) {
            runCatching { installer.abandonSession(sessionId) }
            throw e
        }
    }

    private fun openInstallSettings(result: MethodChannel.Result) {
        try {
            val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${activity.packageName}"))
            } else {
                Intent(Settings.ACTION_SECURITY_SETTINGS)
            }
            activity.startActivity(intent)
            result.success(true)
        } catch (e: Exception) {
            Log.e(logTag, "Failed to open the install settings", e)
            result.error("settings_unavailable", e.message, null)
        }
    }

    private companion object {
        /** Must match the directory Rust downloads into (`updateDir` is passed to Dart). */
        const val UPDATE_DIR_NAME = "belawo-update"
    }
}
