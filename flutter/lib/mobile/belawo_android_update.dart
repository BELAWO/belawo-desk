// BELAWO: Android update notice. A sideloaded app cannot update itself silently, so the app
// notices a newer release, downloads the APK, verifies it and hands it to the system installer,
// which asks the user. Dart only drives the dialogs; everything that decides lives elsewhere:
//   Rust   src/belawo_update/android.rs + libs/belawo_update_core  (manifest, download, SHA256, gate)
//   Kotlin ApkUpdater.kt                                            (APK identity, installer, settings)
import 'dart:async';
import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/consts.dart';

import '../common.dart';
import '../models/model.dart';
import '../models/platform_model.dart';
import '../models/state_model.dart';

/// Automatic check at most once per day (enforced in Rust, with a timestamp in the local options).
const Duration _kStartCheckDelay = Duration(seconds: 5);
const Duration _kProgressPollInterval = Duration(milliseconds: 300);

class BelawoAndroidUpdate {
  static bool _busy = false;

  /// Called once at app start (Android only). Silent: network errors only end up in the log.
  static Future<void> checkOnStart() async {
    if (!isAndroid) return;
    await Future.delayed(_kStartCheckDelay);
    await check(manual: false);
  }

  /// True while a session is open (someone controls this phone, or this app controls another
  /// device): nothing is checked, downloaded or installed then.
  static bool get isSessionActive =>
      gFFI.serverModel.clients.any((c) => !c.disconnected) ||
      !stateGlobal.isInMainPage;

  /// Looks for a newer release. `manual` is the "Check for updates" entry: it ignores the 24 h
  /// interval and tells the user what happened. Returns true when an update is offered.
  static Future<bool> check({required bool manual}) async {
    if (!isAndroid || _busy) return false;
    if (isSessionActive) {
      if (manual) showToast(translate('belawo-update-session-tip'));
      return false;
    }
    _busy = true;
    try {
      final platform = await _platformInfo();
      final res = _decode(await bind.mainBelawoAndroidUpdateCheck(
          force: manual,
          installedVersionCode: platform.versionCode,
          deviceAbis: platform.abis));
      if (res['ok'] != true) {
        debugPrint('belawo update check failed: ${res['error']}');
        if (manual) showToast(translate('belawo-update-check-failed-tip'));
        return false;
      }
      final update = res['update'];
      if (update is Map && update['version'] is String) {
        stateGlobal.updateVersion.value = update['version'] as String;
        // Non-empty: shows the update bar of the connection page.
        stateGlobal.updateUrl.value = kBelawoAndroidUrl;
        return true;
      }
      stateGlobal.updateVersion.value = '';
      stateGlobal.updateUrl.value = '';
      if (manual) showToast(translate('belawo-up-to-date-tip'));
      return false;
    } catch (e) {
      debugPrint('belawo update check error: $e');
      if (manual) showToast(translate('belawo-update-check-failed-tip'));
      return false;
    } finally {
      _busy = false;
    }
  }

  /// Download, verify and install the update found by [check].
  static Future<void> update() async {
    if (!isAndroid || _busy) return;
    if (isSessionActive) {
      showToast(translate('belawo-update-session-tip'));
      return;
    }
    _busy = true;
    final dialogs = gFFI.dialogManager;
    try {
      final platform = await _platformInfo();
      if (!platform.canInstall) {
        _showPermissionDialog();
        return;
      }
      final progress = ValueNotifier<double?>(null);
      dialogs.show((setState, close, context) => CustomAlertDialog(
            title: Text(translate('Downloading update')),
            content: ValueListenableBuilder<double?>(
                valueListenable: progress,
                builder: (context, value, _) =>
                    LinearProgressIndicator(value: value)),
          ));
      final poller = Timer.periodic(_kProgressPollInterval, (_) {
        final p = _decode(bind.mainBelawoAndroidUpdateProgress());
        final total = (p['total'] as num?)?.toDouble() ?? 0;
        final done = (p['downloaded'] as num?)?.toDouble() ?? 0;
        progress.value = total > 0 ? (done / total).clamp(0.0, 1.0) : null;
      });
      Map<String, dynamic> downloaded;
      try {
        downloaded = _decode(await bind.mainBelawoAndroidUpdateDownload(
            dir: platform.updateDir));
      } finally {
        poller.cancel();
        dialogs.dismissAll();
        progress.dispose();
      }
      if (downloaded['ok'] != true) {
        _showError(translate('belawo-update-failed-tip')
            .replaceAll('{}', '${downloaded['error']}'));
        return;
      }
      final path = downloaded['path'] as String;
      final ids = await _signers(path);
      final verified = _decode(await bind.mainBelawoAndroidUpdateVerify(
          apkPackage: ids['apkPackage'] as String,
          apkVersionCode: (ids['apkVersionCode'] as num).toInt(),
          apkSigners: List<String>.from(ids['apkSigners'] as List),
          installedVersionCode: (ids['installedVersionCode'] as num).toInt(),
          installedSigners:
              List<String>.from(ids['installedSigners'] as List)));
      if (verified['ok'] != true) {
        debugPrint('belawo update refused: ${verified['error']}');
        stateGlobal.updateUrl.value = '';
        stateGlobal.updateVersion.value = '';
        _showError(translate('belawo-update-rejected-tip'));
        return;
      }
      // Only a file that passed every check above reaches the installer; the system asks the user.
      await gFFI.invokeMethodWithResult<bool>(
          'belawo_update_install', {'path': verified['path']});
    } catch (e) {
      debugPrint('belawo update error: $e');
      _showError(translate('belawo-update-failed-tip')
          .replaceAll('{}', _errorText(e)));
    } finally {
      _busy = false;
    }
  }

  /// Failure reported by the system installer (not for "user cancelled").
  static void onInstallResult(dynamic arguments) {
    final message = (arguments is Map ? arguments['message'] : null) ?? '';
    _showError(translate('belawo-update-install-failed-tip')
        .replaceAll('{}', '$message'));
  }

  static Future<_PlatformInfo> _platformInfo() async {
    final m = await gFFI.invokeMethodWithResult<Map>('belawo_update_info');
    if (m == null) throw 'no platform info';
    return _PlatformInfo(
        versionCode: (m['versionCode'] as num).toInt(),
        abis: List<String>.from(m['abis'] as List),
        updateDir: m['updateDir'] as String,
        canInstall: m['canInstall'] == true);
  }

  static Future<Map> _signers(String path) async {
    final m = await gFFI
        .invokeMethodWithResult<Map>('belawo_update_signers', {'path': path});
    if (m == null) throw 'no APK identity';
    return m;
  }

  static Map<String, dynamic> _decode(String json) =>
      Map<String, dynamic>.from(jsonDecode(json) as Map);

  static String _errorText(Object e) =>
      e is PlatformException ? (e.message ?? e.code) : '$e';

  static void _showPermissionDialog() {
    final dialogs = gFFI.dialogManager;
    dialogs.show((setState, close, context) => CustomAlertDialog(
          title: Text(translate('Update now')),
          content: Text(translate('belawo-update-permission-tip')),
          actions: [
            dialogButton('Cancel', isOutline: true, onPressed: close),
            dialogButton('Open settings', onPressed: () {
              close();
              gFFI.invokeMethod('belawo_update_install_settings');
            }),
          ],
          onCancel: close,
        ));
  }

  static void _showError(String text) {
    final dialogs = gFFI.dialogManager;
    dialogs.show((setState, close, context) => CustomAlertDialog(
          title: Text(translate('Update now')),
          content: Text(text),
          actions: [dialogButton('Close', onPressed: close)],
          onCancel: close,
        ));
  }
}

class _PlatformInfo {
  final int versionCode;
  final List<String> abis;
  final String updateDir;
  final bool canInstall;

  const _PlatformInfo(
      {required this.versionCode,
      required this.abis,
      required this.updateDir,
      required this.canInstall});
}
