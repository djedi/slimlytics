import { NavigationContainer, createNavigationContainerRef } from '@react-navigation/native';
import { createNativeStackNavigator, type NativeStackScreenProps } from '@react-navigation/native-stack';
import { useEffect, useState } from 'react';
import { Button, StyleSheet, Text, View } from 'react-native';
import { analytics, reportInstallation, setConsent, track, trackScreen } from './analytics';

type Screens = { Home: undefined; Pricing: undefined };
const Stack = createNativeStackNavigator<Screens>();
const navigationRef = createNavigationContainerRef<Screens>();

// Repeated calls for the same screen are skipped, so both callbacks can share this.
const onScreen = () => trackScreen(navigationRef.getCurrentRoute());

function Home({ navigation }: NativeStackScreenProps<Screens, 'Home'>) {
  return (
    <View style={styles.screen}>
      <Text style={styles.title}>Slimlytics example</Text>
      <Button title="See pricing" onPress={() => navigation.navigate('Pricing')} />
    </View>
  );
}

function Pricing() {
  return (
    <View style={styles.screen}>
      <Text style={styles.title}>Pricing</Text>
      <Button title="Sign up" onPress={() => track('signup_click', { plan: 'pro' })} />
    </View>
  );
}

function ConsentBar() {
  const [granted, setGranted] = useState(() => analytics().diagnostics().consent === 'granted');
  const choose = (value: boolean) => { setConsent(value); setGranted(value); };
  // Asks on every launch. Store the answer in your app and pass it as the initial `consent`.
  return (
    <View style={styles.consent}>
      <Text>{granted ? 'Usage analytics are on.' : 'Allow anonymous usage analytics?'}</Text>
      <Button title={granted ? 'Turn off' : 'Allow'} onPress={() => choose(!granted)} />
    </View>
  );
}

export default function App() {
  const [status, setStatus] = useState('');
  useEffect(() => {
    if (__DEV__) void reportInstallation().then(setStatus);
  }, []);
  return (
    <View style={styles.app}>
      <NavigationContainer ref={navigationRef} onReady={onScreen} onStateChange={onScreen}>
        <Stack.Navigator>
          <Stack.Screen name="Home" component={Home} />
          <Stack.Screen name="Pricing" component={Pricing} />
        </Stack.Navigator>
      </NavigationContainer>
      <ConsentBar />
      {status ? <Text style={styles.status}>{status}</Text> : null}
    </View>
  );
}

const styles = StyleSheet.create({
  app: { flex: 1 },
  screen: { flex: 1, alignItems: 'center', justifyContent: 'center', gap: 16 },
  title: { fontSize: 24 },
  consent: { alignItems: 'center', padding: 16, gap: 8 },
  status: { fontSize: 12, padding: 16 }
});
