import { Component } from 'react'

// Keep recovery independent of the failing component and its data.
export default class ComponentBoundary extends Component {
  state = { failed: false }

  static getDerivedStateFromError() {
    return { failed: true }
  }

  componentDidCatch(error, info) {
    console.error('[openremote] component render failed:', this.props.label, error, info.componentStack)
  }

  render() {
    if (!this.state.failed) return this.props.children
    const { label, fallback } = this.props
    if (fallback !== undefined) return fallback
    return (
      <div className="vb-component" role="status">
        {label} unavailable.{' '}
        <button type="button" className="vb-btn" onClick={() => this.setState({ failed: false })}>
          Try again
        </button>
      </div>
    )
  }
}

// Invoke render helpers below the boundary, not in the parent render.
export function RenderPart({ render }) {
  return render()
}
