import { Component, createRef } from 'react'

// Retain the last open tree for the duration of a close, even when its
// parent has stopped supplying it. A second click reverses the grid in place.
export default class MotionFold extends Component {
  ref = createRef()
  state = { content: null }

  static getDerivedStateFromProps({ open, children }) {
    return open ? { content: children } : null
  }

  componentDidUpdate(previous) {
    if (!previous.open || this.props.open) return
    const [closing] = this.ref.current.getAnimations?.() ?? []
    this.closing = closing
    const release = () => {
      if (this.ref.current && !this.props.open && closing === this.closing) this.setState({ content: null })
    }
    if (closing) closing.finished.then(release, release)
    else release()
  }

  render() {
    const { open, id } = this.props
    return (
      <div className="motion-fold" ref={this.ref} inert={!open}>
        <div id={id} hidden={!open && this.state.content === null}>{this.state.content}</div>
      </div>
    )
  }
}
