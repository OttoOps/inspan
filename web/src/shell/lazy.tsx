import { Component, createElement, use, type ComponentType, type ReactNode } from "react";

type Loader = () => Promise<void>;

const loaders: Loader[] = [];
const resets: (() => void)[] = [];

export type LazyComponent<P extends object> = ComponentType<P> & { preload: Loader; warm: () => void };

export function lazyPart<P extends object>(load: () => Promise<ComponentType<P>>): LazyComponent<P> {
  let loaded: ComponentType<P> | null = null;
  let pending: Promise<void> | null = null;
  let failed = false;
  const preload: Loader = () =>
    (pending ??= load().then(
      (c) => {
        loaded = c;
      },
      (e: unknown) => {
        failed = true;
        throw e;
      },
    ));
  loaders.push(preload);
  resets.push(() => {
    if (!failed) return;
    failed = false;
    pending = null;
  });
  const warm = () => {
    preload().catch(() => {
      failed = false;
      pending = null;
    });
  };
  function Lazy(props: P): ReactNode {
    if (loaded) return createElement(loaded, props);
    use(preload());
    return loaded ? createElement(loaded, props) : null;
  }
  return Object.assign(Lazy, { preload, warm });
}

export function preloadParts(): Promise<void[]> {
  return Promise.all(loaders.map((l) => l()));
}

interface GuardState {
  failed: boolean;
}

export class PartGuard extends Component<{ name: string; children: ReactNode }, GuardState> {
  override state: GuardState = { failed: false };

  static getDerivedStateFromError(): GuardState {
    return { failed: true };
  }

  override render(): ReactNode {
    if (!this.state.failed) return this.props.children;
    return (
      <p className="notice part-failed" role="alert">
        {`${this.props.name} did not load. `}
        <button type="button" className="pbtn" onClick={() => {
            for (const reset of resets) reset();
            this.setState({ failed: false });
          }}>
          Try again
        </button>
      </p>
    );
  }
}
