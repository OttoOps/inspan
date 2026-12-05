import { Component, createElement, use, type ComponentType, type ReactNode } from "react";

type Loader = () => Promise<void>;

const loaders: Loader[] = [];

export type LazyComponent<P extends object> = ComponentType<P> & { preload: Loader };

export function lazyPart<P extends object>(load: () => Promise<ComponentType<P>>): LazyComponent<P> {
  let loaded: ComponentType<P> | null = null;
  let pending: Promise<void> | null = null;
  const preload: Loader = () =>
    (pending ??= load().then(
      (c) => {
        loaded = c;
      },
      (e: unknown) => {
        pending = null;
        throw e;
      },
    ));
  loaders.push(preload);
  function Lazy(props: P): ReactNode {
    if (loaded) return createElement(loaded, props);
    use(preload());
    return loaded ? createElement(loaded, props) : null;
  }
  return Object.assign(Lazy, { preload });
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
        <button type="button" className="pbtn" onClick={() => this.setState({ failed: false })}>
          Try again
        </button>
      </p>
    );
  }
}
