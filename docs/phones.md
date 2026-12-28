# Nutriterm On Your Phone

**1.0.1** · [Android 10+](#android) · [iPhone with iOS 16+](#iphone)

You can [log your first meal](#first-launch) offline. [Sync](#sync-with-your-server) is optional.

<p align="center"><img src="showcase/phone.png" width="34%" alt="Diary on a phone"> &nbsp; <img src="showcase/phone-trends.png" width="34%" alt="Trends on a phone"></p>

**Already using Nutriterm?** Choose **More → Export full backup** for each diary before updating. Install over your current copy. If the signature differs, keep the old app. Uninstalling deletes local diaries.

## Android

You need **Android 10 or newer** and about **1 GB free**.

1. On the phone, download [`Nutriterm-1.0.1-Android.apk`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/Nutriterm-1.0.1-Android.apk).
2. Open it and choose **Install**. If Android asks, allow your browser or file manager to install this app. Follow your device’s policy if installation is restricted.
3. Turn off **Allow from this source** in Settings if you enabled it. Open Nutriterm.

You can check the file’s checksum and signing certificate on [nutriterm.com](https://nutriterm.com/checksums). If Android reports an incompatible package, keep your current copy and check the signing identity and version.

## iPhone

iPhones can’t install an app from a GitHub download. You can build it yourself on a Mac with your own Apple account.

1. On the Mac, install [Xcode](https://developer.apple.com/xcode/) with support for the phone’s iOS version. Open it once and finish installing any components. You also need [XcodeGen](https://github.com/yonaskolb/XcodeGen) and Python 3.11 or newer. With [Homebrew](https://brew.sh), run `brew install xcodegen python`.
2. Download and extract [`nutriterm-mobile-1.0.1-source.tar.gz`](https://github.com/Nutriterm/nutriterm/releases/download/v1.0.1/nutriterm-mobile-1.0.1-source.tar.gz).
3. Connect the iPhone to the Mac and unlock it. Complete pairing and follow [Apple’s Developer Mode steps](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device) if prompted. Reconnect after restarting.
4. Follow `ios/README.md` in the source to choose your team, then build and run.

With a free Apple account the app stops opening after 7 days, until you run it from Xcode again. Your diary stays on the phone.

## First Launch

1. Choose **Keep on this phone**. On **Diary**, tap **+** beside a meal.
2. Type a food name in **Search foods**. Try adding a brand to narrow the results.
3. Select a food, choose a serving or enter a weight, then tap **Add food**. Close and reopen the app to check that the meal is there.

Next time, tap a portion under **Add again** to repeat it. To set goals, open **Profile → Guided Setup**.

**Coming from another tracker?** Open **More → Import from another tracker** and choose its export. [Where to find the files](import.md#which-files-to-use).

<details>
<summary><strong>Find A Packaged Food By Barcode</strong></summary>

Tap **+ → Scan**. Type every digit, including leading zeros, and tap **Look up barcode**. Or choose **Scan with camera**. Camera access is optional. iPhone scanning needs an A12 chip or newer. On an iPhone 8 or X, type the digits.

Compare the result and portion with your package. If the code isn’t on your phone, Nutriterm asks whether to look it up online or add the food from its label. [More about barcode lookup](logging.md#find-a-package-by-barcode)

The Android download includes a 295 MB index of 430,683 package codes from USDA Branded Foods (October 2024). The first search can take longer while Android prepares it. An app you build from source leaves out the index unless you add it. Your own saved labels still work.

</details>

## Sync With Your Server

Use this to share one diary across devices.

1. Let your phone reach the server. At home, [turn on the home network option](self-hosting.md#home-network). To sync anywhere, [set up a private HTTPS address](self-hosting.md#phone). You don’t need a domain or an open port.
2. [Create a device key](self-hosting.md#create-a-device-key) on the server for this phone only. Transfer it privately, for example with a password manager. Anyone with the key can read and change the shared diary.
3. Choose **Connect to my server** at first launch or open **More → Storage & Sync**. Enter the server’s address, such as `http://192.168.1.20:8174`, and paste the 64-character key into **Device key**. If an iPhone asks to find devices on your local network, tap **Allow**.
4. Back up both diaries. Tap **Connect and review** and check the dates and counts. If they look right, tap **Approve first sync**. You can then turn on automatic sync, which runs while the app is open.

Packaged foods you log on the phone sync by themselves. Your other devices show them as custom foods.

**Switch to standalone** keeps the diary on your phone. Revoke the phone’s key on the server to end access.

<details>
<summary><strong>If Sync Stops</strong></summary>

**Can’t connect?** Connect to your home or private network, or turn on Tailscale if you use it. Then open the same address in your phone’s browser. A blank or “not found” page means the server is reachable, so check the key. For a timeout at home, [check the server’s option and firewall](self-hosting.md#home-network). For a certificate warning, [check your HTTPS setup](self-hosting.md#phone).

**Packaged food missing?** It comes from a computer’s optional catalog. [Use custom copies](../self-host/README.md#share-optional-foods) on that computer and sync it first. Then review sync on your phone.

</details>

## Apple Health And Health Connect

**More → Apple Health**, or **More → Health Connect** on Android 14 and newer, connects your diary to what your watch or scale records. Reading and writing are separate choices, and both start off.

- **Reading** fills in the workouts, weight, body fat and sleep you choose. It happens while the app is open and goes back 30 days at most. What you entered yourself is never replaced.
- **Writing** adds the food and weight you log. When you change or delete one, its record follows. Nutriterm only touches its own records.
- **Workouts** add to your daily budget. If your activity level already includes them, choose a lower one.

If you sync, Health Connect needs a server with an [HTTPS address](self-hosting.md#phone). It can’t be on together with plain HTTP. Apple Health works with either.

Turn on sharing in the watch or scale’s own app first. If nothing arrives on an iPhone, check **Settings → Privacy & Security → Health → Nutriterm**.

## Home Screen Widget

The widget shows what is left of today’s budget and your protein, carbs and fat. One button adds a food and the other scans a barcode.

- **Android** — Press and hold the home screen, open **Widgets** and pick Nutriterm. Make it two cells wide for the small layout.
- **iPhone** — Press and hold the home screen and choose **Edit → Add Widget**. In the small size the buttons need iOS 17.

## Move To Another Phone

System backups and phone transfers leave out your diary.

1. On the old phone, choose **More → Export full backup** for each diary. The files aren’t encrypted, so transfer them privately.
2. On the new phone, choose **Keep on this phone**. Open **More → Restore backup** and select the file.
3. Review the counts and tap **Open offline copy**. This opens a separate diary without a server connection. Pair it again if you use Sync.
