import type { ConfModel } from "./model";
import { Effective, Field, Slot } from "./fields";
import { SectionLinks } from "./SectionLinks";
import { AddMember, Members, NewPool, PoolCard, PoolsHead, RenameForm, Live } from "./pools";
import type { Item } from "./sections";

function itemKey(it: Item, i: number): string {
  switch (it.t) {
    case "field":
      return it.f.uid;
    case "slot":
      return it.uid;
    case "pool":
      return "pool:" + it.name;
    default:
      return `${it.t}:${i}`;
  }
}

export function Items({ m, items }: { m: ConfModel; items: readonly Item[] }) {
  return items.map((it, i) => <ItemView key={itemKey(it, i)} m={m} it={it} />);
}

function ItemView({ m, it }: { m: ConfModel; it: Item }) {
  switch (it.t) {
    case "field":
      return <Field m={m} f={it.f} />;
    case "slot":
      return <Slot uid={it.uid} />;
    case "meta": {
      const link = it.link;
      return (
        <>
          <p className="meta" data-part={it.part}>
            {it.text}
            {link && <> <button className="linkish" type="button" onClick={() => m.goTo(link.field)}>{link.label}</button></>}
          </p>
          {it.part === "local" && <SectionLinks label="Local setup" links={[["Manage local model", ".ud h3"]]} />}
        </>
      );
    }
    case "grid":
      return (
        <div className={m.tab === "pools" ? "conf-grid" : "conf-rows"}>
          <Items m={m} items={it.items} />
        </div>
      );
    case "group":
      return (
        <div className="conf-group">
          {it.head === undefined ? null : <h4 tabIndex={-1}>{it.head}</h4>}
          <Items m={m} items={it.items} />
        </div>
      );
    case "named":
      return (
        <div className="conf-field">
          <span className="conf-name">{it.label}</span>
          <Items m={m} items={it.items} />
        </div>
      );
    case "details":
      return <Effective label={it.label} effective={it.effective} />;
    case "live":
      return <Live m={m} name={it.name} index={it.index} />;
    case "poolsHead":
      return <PoolsHead m={m} />;
    case "pool":
      return (
        <PoolCard m={m} name={it.name} used={it.used} renaming={it.renaming}>
          <Items m={m} items={it.items} />
        </PoolCard>
      );
    case "rename":
      return <RenameForm m={m} name={it.name} />;
    case "members":
      return (
        <Members
          m={m}
          name={it.name}
          count={it.count}
          list={it.list.map(({ index, items }) => ({ index, body: <Items m={m} items={items} /> }))}
        />
      );
    case "addMember":
      return <AddMember m={m} name={it.name} count={it.count} />;
    case "newPool":
      return <NewPool m={m} />;
  }
}
