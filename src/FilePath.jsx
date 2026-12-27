/// The path as it is, in two parts, so a phone can put the name first.
export default function FilePath({ path }) {
  const cut = Math.max(path.lastIndexOf('/'), path.lastIndexOf('\\')) + 1
  return <><span className="chg-dir">{path.slice(0, cut)}</span><span className="chg-name">{path.slice(cut)}</span></>
}
