import * as React from "react";

interface Props {
  /** Changes only with the frame, unlike the styled children. */
  source: React.ReactNode;
  children: React.ReactNode;
  onError: (error: unknown) => void;
}

/** Keep the last good picture when the browser rejects a frame's markup. */
export class Picture extends React.Component<Props, { error?: unknown }> {
  state: { error?: unknown } = {};
  private good?: React.ReactNode;
  private tried?: React.ReactNode;
  private failed = false;

  static getDerivedStateFromError(error: unknown) {
    return { error };
  }

  componentDidCatch(error: unknown) {
    this.props.onError(error);
  }

  componentDidMount() {
    this.componentDidUpdate();
  }

  componentDidUpdate() {
    if (this.failed) return;
    this.good = this.props.children;
    if (this.state.error !== undefined) this.setState({ error: undefined });
  }

  render() {
    const { source, children } = this.props;
    // Try every frame once. React renders again after a failure.
    this.failed = this.state.error !== undefined && this.tried === source;
    this.tried = source;
    if (!this.failed) return children;
    // Without any picture the player cannot start.
    if (this.good === undefined) throw this.state.error;
    return this.good;
  }
}
