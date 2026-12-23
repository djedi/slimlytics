# React Native example

A two-screen Expo app using React Navigation, with a consent prompt, one custom event and an on-screen
installation check in development. The full guide is [docs/REACT_NATIVE.md](../../../docs/REACT_NATIVE.md).

```sh
# From the tracker directory: build the package the example installs
npm ci && npm run build
cd examples/react-native
npm ci --install-links --ignore-scripts   # copy the package rather than linking outside the project
cp .env.example .env   # then set the write key, endpoint and app origin
npm start              # press i for iOS or a for Android
```

After rebuilding the tracker, run `npm install --install-links ../..` to copy the new build.
`npm run check` type-checks the app, and `npm run bundle` builds both JavaScript bundles without a simulator.
If Expo reports version mismatches, run `npx expo install --fix`.

`analytics.ts` holds all the Slimlytics code; `App.tsx` calls it from `NavigationContainer`.
