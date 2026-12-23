/** Stands in for the `react-native` module when tests load `examples/react-native/analytics.ts`. */
type Listener = (state: string) => void;
const listeners = new Set<Listener>();

export const Platform = { OS: 'android', Version: 35, constants: { Release: '15' } };
export const Dimensions = { get: () => ({ width: 412 }) };
export const AppState = {
  addEventListener(_type: 'change', listener: Listener) {
    listeners.add(listener);
    return { remove: () => { listeners.delete(listener); } };
  },
  emit: (state: string) => listeners.forEach((listener) => listener(state))
};
