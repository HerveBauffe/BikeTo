<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo.svg">
    <img src="assets/logo-light.svg" alt="BikeTo" width="200">
  </picture>
</p>

# BikeTo

An indoor cycling training app for Android and Linux: plan, ride, analyse, all in one place.

<p align="center">
  <img src="assets/screenshots/today.png" alt="Today: the week and the session of the day" width="24%">
  <img src="assets/screenshots/ride.png" alt="Riding a workout in ERG" width="24%">
  <img src="assets/screenshots/progress.png" alt="Fitness, fatigue and form" width="24%">
  <img src="assets/screenshots/library.png" alt="Workout library" width="24%">
</p>

> [!IMPORTANT]
> Disclaimer: this application has been sloppily vibe-coded.

No ads nor analytics and no account. Your data stays on your device, unless you turn on sync with Garmin Connect or your own WebDAV server (Nextcloud, for example).

# Download

Get the APK or the Linux packages from the [Releases page](https://github.com/HerveBauffe/BikeTo/releases).

## Requirements

- Android 8.0 or later (64-bit ARM), or a Linux desktop
- A smart trainer that supports FTMS (most recent ones do)

Mostly tested with a Wahoo KICKR CORE 2 and a Zwift Ride. Other hardware should work, so please open an issue if it doesn't.

# Features

- ERG riding on any FTMS trainer, even with the phone's screen off
- Zwift Ride, Click and Play controllers to run your session, with virtual shifting in free ride
- Training planner, with automatic plans that fit your schedule and adapt when it changes
- Strength workouts that adapt to your plan and run on your Garmin watch
- Progress analysis: CTL, form, TSS, monotony, NP, IF, power curve...
- Weekly, monthly and yearly statistics
- Workout library, with an automatic generator, a block editor and `.zwo` import/export
- Gear and parts wear tracking across different bikes
- Garmin Connect sync: activities and weight in, planned sessions out

The [guide](docs/GUIDE.md) explains how everything works.

# Why did I do it

I grew tired of having Garmin to record my workouts, intervals.icu to plan my training, Dreeve for long-term statistics and gear tracking, MyWhoosh to ride my home trainer and Strava as a backup to Dreeve. I wanted a do-it-all app that was fast, snappy, light to run and didn't include anything useless.

# Roadmap

- Optimize the auto training plan, switch to rolling days instead of weeks for triggers
- Add more per activity analysis, closer to Strava.
- Progression on strength trainings and more fine-tuning over the proposed sets.
- "Fit my Kit" strength sessions, with pull-up bars, weights, bench etc.
- Fix the virtual gears feel

# Build

## Requirements

- Node.js 22.12 or later, and Rust 1.90 or later
- The [Tauri system dependencies](https://v2.tauri.app/start/prerequisites/) for your distribution
- For Android: a JDK, the Android SDK (platform 37) and NDK, with `JAVA_HOME`, `ANDROID_HOME` and `NDK_HOME` set, and `rustup target add aarch64-linux-android`

Run everything from the repo root, after `npm install`.

## Development

```bash
npm run tauri dev                          # desktop app with hot reload
cargo test --workspace && npm test         # tests
```

## Linux (rpm, deb, AppImage)

```bash
npm run tauri build
```

The packages end up in `target/release/bundle/`.

## Android (APK)

```bash
npm run tauri android build -- --apk --target aarch64
```

The APK ends up in `src-tauri/gen/android/app/build/outputs/apk/universal/release/`. To install it, it must be signed: put `storeFile`, `storePassword`, `keyAlias` and `keyPassword` in `src-tauri/gen/android/keystore.properties` before building.

# Credits

As I didn't want to start this ai-slopped app from scratch, it builds on some great projects.

Code adapted or included from:

- [zwo-trainer](https://github.com/steffenr/zwo-trainer)
- [Apex-Velo-Lab](https://github.com/dacronje-quant/Apex-Velo-Lab)
- [tauri-plugin-blec](https://github.com/MnlPhlp/tauri-plugin-blec)
- [Onest font](https://github.com/simpals/onest)

Ideas and inspiration only, no code:

- [Dreeve](https://github.com/dreeveapp/dreeve)
- [suffer.online](https://suffer.online/)
- [zwo-workout-builder](https://github.com/steffenr/zwo-workout-builder)
- [croissant-ride](https://github.com/Arthurpfz/croissant-ride)
- [Kalimory](https://github.com/WildeBeast2521/kalimory), for the look of the interface

More details in [NOTICE](NOTICE).

# License

[GPL-3.0-only](LICENSE). BikeTo is not affiliated with Garmin, Zwift or Wahoo.
