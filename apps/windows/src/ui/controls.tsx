"use client";

import { Check, Search, TriangleAlert, Info, X, type LucideIcon } from "lucide-react";
import { AlertDialog, Dialog, DropdownMenu, Switch as RadixSwitch } from "radix-ui";
import { type ComponentProps, type ReactNode, useState } from "react";

export const join = (...names: (string | false | null | undefined)[]) => names.filter(Boolean).join(" ");

const press = "transition-[background-color,opacity,transform] duration-150 active:scale-[0.97] disabled:pointer-events-none disabled:opacity-40";

const looks = {
  main: "bg-fill text-white hover:opacity-90",
  plain: "bg-hover hover:bg-hairline",
  quiet: "hover:bg-hover",
  text: "px-2! text-kural hover:bg-hover",
  live: "bg-live text-white hover:opacity-90",
  danger: "text-live bg-hover hover:bg-hairline",
};

export function Button({ look = "plain", className, ...rest }: ComponentProps<"button"> & { look?: keyof typeof looks }) {
  return (
    <button
      type="button"
      {...rest}
      className={join("inline-flex h-8 shrink-0 items-center justify-center gap-2 rounded-full px-4 font-medium whitespace-nowrap", press, looks[look], className)}
    />
  );
}

/** Its name is shown when the pointer rests on it, and read aloud. */
export function IconButton({ icon: Icon, name, className, size = 16, ...rest }: Omit<ComponentProps<"button">, "name"> & { icon: LucideIcon; name: string; size?: number }) {
  return (
    <button type="button" aria-label={name} title={name} {...rest} className={join("grid size-8 shrink-0 place-items-center rounded-full hover:bg-hover data-[state=open]:bg-hover", press, className)}>
      <Icon size={size} strokeWidth={1.75} aria-hidden />
    </button>
  );
}

export function Field({ label, className, ...rest }: ComponentProps<"input"> & { label: string }) {
  return <input aria-label={label} placeholder={label} spellCheck={false} autoComplete="off" {...rest} className={join("h-8 w-full min-w-0 rounded-lg bg-hover px-3 select-text focus:bg-page focus:ring-1 focus:ring-kural", className)} />;
}

export function SearchField({ label, value, change, className, ...rest }: Omit<ComponentProps<"input">, "value" | "onChange"> & { label: string; value: string; change: (text: string) => void }) {
  return (
    <div className={join("relative flex items-center", className)}>
      <Search size={14} strokeWidth={1.75} className="pointer-events-none absolute left-3 text-quiet" aria-hidden />
      <Field label={label} value={value} onChange={(e) => change(e.target.value)} {...rest} className="rounded-full! px-8" />
      {value && (
        <button type="button" aria-label="Clear" onClick={() => change("")} className="absolute right-1 grid size-6 place-items-center text-quiet">
          <X size={13} strokeWidth={2} aria-hidden />
        </button>
      )}
    </div>
  );
}

export function Switch({ label, on, change, disabled }: { label: string; on: boolean; change: (on: boolean) => void; disabled?: boolean }) {
  return (
    <RadixSwitch.Root aria-label={label} checked={on} onCheckedChange={change} disabled={disabled} className="h-5 w-9 shrink-0 rounded-full bg-quiet/40 p-0.5 transition-colors duration-150 disabled:opacity-40 data-[state=checked]:bg-fill">
      <RadixSwitch.Thumb className="block size-4 rounded-full bg-white shadow-sm transition-transform duration-150 data-[state=checked]:translate-x-4" />
    </RadixSwitch.Root>
  );
}

/** A few choices side by side. */
export function Choices<T extends string>({ label, value, options, change }: { label: string; value: T; options: [T, string][]; change: (value: T) => void }) {
  return (
    <div role="radiogroup" aria-label={label} className="flex shrink-0 rounded-full bg-hover p-0.5">
      {options.map(([one, text]) => (
        <button key={one} type="button" role="radio" aria-checked={one === value} onClick={() => change(one)} className={join("h-7 rounded-full px-3 text-small font-medium transition-colors duration-150", one === value ? "bg-raised shadow-raised" : "text-quiet")}>
          {text}
        </button>
      ))}
    </div>
  );
}

export function Select({ label, value, options, change, className }: { label: string; value: string; options: [string, string][]; change: (value: string) => void; className?: string }) {
  return (
    <select aria-label={label} value={value} onChange={(e) => change(e.target.value)} className={join("h-8 max-w-60 rounded-lg bg-hover px-2", className)}>
      {options.map(([one, text]) => (
        <option key={one} value={one} className="bg-raised">
          {text}
        </option>
      ))}
    </select>
  );
}

// Menus

export type Item =
  | "line"
  | { text: string; do: () => void; off?: boolean; danger?: boolean; checked?: boolean }
  | { text: string; items: Item[]; off?: boolean };

const box = "z-50 min-w-44 rounded-xl bg-raised p-1 shadow-raised data-[state=open]:animate-pop";
const row = "flex h-8 items-center gap-2 rounded-lg px-3 outline-none data-[disabled]:opacity-40 data-[highlighted]:bg-hover";

function Items({ items }: { items: Item[] }) {
  return items.map((item, i) => {
    if (item === "line") return <DropdownMenu.Separator key={i} className="mx-3 my-1 h-px bg-hairline" />;
    if ("items" in item) {
      return (
        <DropdownMenu.Sub key={i}>
          <DropdownMenu.SubTrigger disabled={item.off} className={join(row, "justify-between")}>
            {item.text}
            <span className="text-quiet" aria-hidden>›</span>
          </DropdownMenu.SubTrigger>
          <DropdownMenu.Portal>
            <DropdownMenu.SubContent className={join(box, "max-h-72 overflow-y-auto")} sideOffset={4}>
              <Items items={item.items} />
            </DropdownMenu.SubContent>
          </DropdownMenu.Portal>
        </DropdownMenu.Sub>
      );
    }
    return (
      <DropdownMenu.Item key={i} disabled={item.off} onSelect={item.do} className={join(row, item.danger && "text-live")}>
        <span className="flex-1">{item.text}</span>
        {item.checked && <Check size={14} className="text-kural" aria-label="Chosen" />}
      </DropdownMenu.Item>
    );
  });
}

export function Menu({ items, children, align = "end", opened }: { items: Item[]; children: ReactNode; align?: "start" | "end"; opened?: () => void }) {
  return (
    <DropdownMenu.Root onOpenChange={(open) => open && opened?.()}>
      <DropdownMenu.Trigger asChild>{children}</DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content align={align} sideOffset={4} collisionPadding={8} className={box}>
          <Items items={items} />
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

// Windows over the page

const shade = "fixed inset-0 z-40 bg-[rgb(0_0_0/0.3)]";
const sheet = "fixed top-1/2 left-1/2 z-50 w-96 -translate-x-1/2 -translate-y-1/2 rounded-2xl bg-raised p-5 shadow-raised outline-none";

export type Question = { title: string; text: string; yes: string; danger?: boolean; do: () => void };

/** Asks before something that can't be undone. With `only`, it just tells something. */
export function Ask({ question, close, only }: { question: Question | null; close: () => void; only?: boolean }) {
  return (
    <AlertDialog.Root open={question !== null} onOpenChange={(open) => !open && close()}>
      <AlertDialog.Portal>
        <AlertDialog.Overlay className={shade} />
        {question && (
          <AlertDialog.Content className={sheet}>
            <AlertDialog.Title className="text-heading font-semibold">{question.title}</AlertDialog.Title>
            <AlertDialog.Description className="mt-2 text-quiet">{question.text}</AlertDialog.Description>
            <div className="mt-5 flex justify-end gap-2">
              {!only && (
                <AlertDialog.Cancel asChild>
                  <Button look="quiet">Cancel</Button>
                </AlertDialog.Cancel>
              )}
              <AlertDialog.Action asChild>
                <Button look={question.danger ? "live" : "main"} onClick={question.do}>
                  {question.yes}
                </Button>
              </AlertDialog.Action>
            </div>
          </AlertDialog.Content>
        )}
      </AlertDialog.Portal>
    </AlertDialog.Root>
  );
}

export function Sheet({ title, close, children }: { title: string; close: () => void; children: ReactNode }) {
  return (
    <Dialog.Root open onOpenChange={(open) => !open && close()}>
      <Dialog.Portal>
        <Dialog.Overlay className={shade} />
        <Dialog.Content aria-describedby={undefined} className={sheet}>
          <Dialog.Title className="mb-4 text-heading font-semibold">{title}</Dialog.Title>
          {children}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

// Parts of a page

export function Head({ title, detail, children }: { title: string; detail?: string | undefined; children?: ReactNode }) {
  return (
    <header className="flex items-center gap-3 px-8 pt-6 pb-5">
      <h1 className="text-title font-semibold">{title}</h1>
      {detail && <span className="text-quiet tabular-nums">{detail}</span>}
      <div className="flex-1" />
      {children}
    </header>
  );
}

/** A page with nothing on it yet. */
export function Empty({ icon: Icon, title, text, children }: { icon: LucideIcon; title: string; text: string; children?: ReactNode }) {
  return (
    <div className="flex flex-1 animate-rise flex-col items-center justify-center gap-2 p-6 pb-20 text-center">
      <Icon size={26} strokeWidth={1.4} className="mb-2 text-kural" aria-hidden />
      <h2 className="text-heading font-semibold">{title}</h2>
      <p className="max-w-88 text-quiet">{text}</p>
      <div className="mt-3 flex gap-2">{children}</div>
    </div>
  );
}

/** Something that needs the user, inside a page. */
export function Banner({ text, serious, children }: { text: string; serious?: boolean; children?: ReactNode }) {
  const Icon = serious ? TriangleAlert : Info;
  return (
    <div role="status" className="flex min-h-12 animate-rise items-center gap-3 rounded-xl bg-group py-2 pr-3 pl-4">
      <Icon size={16} strokeWidth={1.75} className={join("shrink-0", serious ? "text-warning" : "text-quiet")} aria-hidden />
      <p className="flex-1">{text}</p>
      {children}
    </div>
  );
}

const colours = ["#2f6f8f", "#8a5a2b", "#7a4b7d", "#4c7040", "#9a4a55", "#4f5d94"];

/** A person's first letter, always in the same colour for the same name. */
export function Initial({ name, size = 28 }: { name: string; size?: number }) {
  const colour = colours[[...name].reduce((sum, x) => (sum * 31 + x.codePointAt(0)!) % 9973, 0) % colours.length];
  return (
    <span aria-hidden className="grid shrink-0 place-items-center rounded-full font-semibold text-white" style={{ width: size, height: size, fontSize: size * 0.43, background: colour }}>
      {[...name][0]?.toUpperCase()}
    </span>
  );
}

/** Uses `ask(question)` anywhere on a page, with `asked` once in it. */
export function useAsk() {
  const [question, ask] = useState<Question | null>(null);
  return { ask, asked: <Ask question={question} close={() => ask(null)} /> };
}
