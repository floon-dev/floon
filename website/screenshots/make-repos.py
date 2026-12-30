#!/usr/bin/env python3
"""Builds the repositories of the staged home, as a developer of a small
web shop would have them: the shop itself, its API, the docs and their
dotfiles. Each gets a real history; the shop is left on a feature branch
with commits to push and changes not committed yet, so that floon's git
panel and diff viewer have something true to show. Two more branches lie
beside it, for the list of branches, and the shop has a small SQLite
database that its `.env` names, for the Database tool.

    make-repos.py             builds what is missing
    make-repos.py --fresh     throws the repositories away and builds them anew
    make-repos.py --database  writes only the shop's database and `.env` anew
"""
import os
import shutil
import sqlite3
import subprocess
import sys
import textwrap
from datetime import datetime, timedelta

HERE = os.path.dirname(os.path.abspath(__file__))
STAGE = os.environ["SHOTS_STAGE"]
HOME = os.path.join(STAGE, "home")
REMOTES = os.path.join(STAGE, "remotes")

ENV = {
    "HOME": HOME,
    "PATH": os.environ["PATH"],
    "LANG": "C.UTF-8",
    # The stage lies inside floon's own repository: never look up there.
    "GIT_CEILING_DIRECTORIES": STAGE,
}


# From the day of the last commit below to yesterday.
MOVED = timedelta(days=(datetime.now().date() - datetime(2026, 12, 4).date()).days - 1)


def git(repo, *args, date=None):
    env = dict(ENV)
    if date:
        # As old as they would be if the last commit was made yesterday.
        at = (datetime.fromisoformat(date) + MOVED).isoformat()
        env["GIT_AUTHOR_DATE"] = env["GIT_COMMITTER_DATE"] = at
    subprocess.run(["git", "-C", repo, *args], check=True, env=env, stdout=subprocess.DEVNULL)


def write(repo, path, text):
    full = os.path.join(repo, path)
    os.makedirs(os.path.dirname(full), exist_ok=True)
    with open(full, "w") as file:
        file.write(textwrap.dedent(text).lstrip("\n"))


def commit(repo, message, date):
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", message, date=date)


def start(name):
    """An empty repository with a remote to push to; None if it is there."""
    repo = os.path.join(HOME, name)
    if os.path.exists(repo):
        return None
    remote = os.path.join(REMOTES, name + ".git")
    os.makedirs(repo)
    os.makedirs(REMOTES, exist_ok=True)
    subprocess.run(["git", "init", "-q", "--bare", "-b", "main", remote], check=True, env=ENV)
    git(repo, "init", "-q", "-b", "main")
    git(repo, "remote", "add", "origin", remote)
    return repo


def shop():
    repo = start("shop")
    if not repo:
        return
    write(repo, ".gitignore", """
        node_modules/
        .env
        .claude/
        *.log
        *.sqlite
    """)
    write(repo, "package.json", """
        {
          "name": "shop",
          "private": true,
          "type": "module",
          "scripts": {
            "dev": "node --watch --watch-preserve-output src/server.ts",
            "test": "node --test"
          }
        }
    """)
    write(repo, "README.md", """
        # shop

        The storefront: catalog, cart and checkout.

        ```sh
        npm run dev    # http://localhost:3001
        npm test
        ```

        Prices are kept in cents. Money is only formatted in the views.
    """)
    write(repo, "src/lib/money.ts", """
        /** An amount of money in cents: never a fraction. */
        export type Cents = number;

        export function formatMoney(amount: Cents, currency = "EUR"): string {
          return new Intl.NumberFormat("en-IE", { style: "currency", currency }).format(amount / 100);
        }

        /** A share of an amount, e.g. a tax or a discount. */
        export function percentOf(amount: Cents, percent: number): Cents {
          return Math.floor((amount * percent) / 100);
        }
    """)
    write(repo, "src/catalog/products.ts", """
        import type { Cents } from "../lib/money.ts";

        export interface Product {
          id: string;
          name: string;
          price: Cents;
          weightGrams: number;
        }

        export const products: Product[] = [
          { id: "mug", name: "Enamel mug", price: 1490, weightGrams: 180 },
          { id: "tote", name: "Canvas tote bag", price: 1900, weightGrams: 240 },
          { id: "notebook", name: "Dotted notebook", price: 1250, weightGrams: 310 },
          { id: "poster", name: "Riso poster, A2", price: 2400, weightGrams: 120 },
        ];

        export function findProduct(id: string): Product | undefined {
          return products.find((product) => product.id === id);
        }
    """)
    write(repo, "src/server.ts", """
        import { createServer } from "node:http";
        import { products } from "./catalog/products.ts";
        import { layout } from "./views/layout.ts";

        const port = Number(process.env.PORT ?? 3001);

        const server = createServer((request, response) => {
          const started = performance.now();
          const { pathname } = new URL(request.url ?? "/", `http://${request.headers.host}`);
          let status = 200;
          let body = "";
          if (pathname === "/") {
            body = layout("Shop", products.map((product) => `<li>${product.name}</li>`).join(""));
          } else {
            status = 404;
            body = layout("Not found", "<p>There is nothing here.</p>");
          }
          response.writeHead(status, { "content-type": "text/html; charset=utf-8" });
          response.end(body);
          const took = Math.round(performance.now() - started);
          console.log(`${request.method} ${pathname} ${status} in ${took} ms`);
        });

        server.listen(port, () => console.log(`ready on http://localhost:${port}`));
    """)
    write(repo, "src/views/layout.ts", """
        export function layout(title: string, content: string): string {
          return `<!doctype html>
        <html lang="en">
        <head><meta charset="utf-8"><title>${title}</title><link rel="stylesheet" href="/styles.css"></head>
        <body><header><a href="/">Shop</a> <a href="/cart">Cart</a></header><main>${content}</main></body>
        </html>`;
        }
    """)
    write(repo, "public/styles.css", """
        body { font: 16px/1.5 system-ui, sans-serif; margin: 0 auto; max-width: 720px; padding: 24px; }
        header { display: flex; gap: 16px; margin-bottom: 32px; }
        table { border-collapse: collapse; width: 100%; }
        td, th { border-bottom: 1px solid #ddd; padding: 8px 0; text-align: left; }
        .amount { text-align: right; font-variant-numeric: tabular-nums; }
    """)
    commit(repo, "Catalog and a server to show it", "2026-11-02T09:12:00")

    write(repo, "src/cart/cart.ts", """
        import { findProduct } from "../catalog/products.ts";
        import type { Cents } from "../lib/money.ts";

        export interface CartItem {
          productId: string;
          name: string;
          price: Cents;
          quantity: number;
        }

        export interface Cart {
          items: CartItem[];
        }

        export function emptyCart(): Cart {
          return { items: [] };
        }

        export function addItem(cart: Cart, productId: string, quantity = 1): Cart {
          const product = findProduct(productId);
          if (!product) throw new Error(`No such product: ${productId}`);
          const existing = cart.items.find((item) => item.productId === productId);
          if (existing) {
            return {
              items: cart.items.map((item) =>
                item === existing ? { ...item, quantity: item.quantity + quantity } : item,
              ),
            };
          }
          return {
            items: [...cart.items, { productId, name: product.name, price: product.price, quantity }],
          };
        }

        export function removeItem(cart: Cart, productId: string): Cart {
          return { items: cart.items.filter((item) => item.productId !== productId) };
        }

        export function itemCount(cart: Cart): number {
          return cart.items.reduce((count, item) => count + item.quantity, 0);
        }
    """)
    write(repo, "test/cart.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { addItem, emptyCart, itemCount, removeItem } from "../src/cart/cart.ts";

        test("adding the same product twice raises its quantity", () => {
          const cart = addItem(addItem(emptyCart(), "mug"), "mug", 2);
          assert.equal(cart.items.length, 1);
          assert.equal(itemCount(cart), 3);
        });

        test("removing a product takes all of it out", () => {
          const cart = removeItem(addItem(emptyCart(), "tote", 2), "tote");
          assert.deepEqual(cart.items, []);
        });

        test("an unknown product is refused", () => {
          assert.throws(() => addItem(emptyCart(), "unicorn"), /No such product/);
        });
    """)
    commit(repo, "Cart: add and remove items", "2026-11-04T14:30:00")

    write(repo, "src/cart/total.ts", """
        import { percentOf, type Cents } from "../lib/money.ts";
        import type { Cart } from "./cart.ts";

        /** VAT in percent. */
        export const TAX_RATE = 19;

        export interface Totals {
          subtotal: Cents;
          tax: Cents;
          total: Cents;
        }

        export function subtotal(cart: Cart): Cents {
          return cart.items.reduce((sum, item) => sum + item.price * item.quantity, 0);
        }

        export function totals(cart: Cart): Totals {
          const net = subtotal(cart);
          const tax = percentOf(net, TAX_RATE);
          return { subtotal: net, tax, total: net + tax };
        }
    """)
    write(repo, "test/total.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { addItem, emptyCart } from "../src/cart/cart.ts";
        import { totals } from "../src/cart/total.ts";

        test("an empty cart costs nothing", () => {
          assert.deepEqual(totals(emptyCart()), { subtotal: 0, tax: 0, total: 0 });
        });

        test("tax is added on top of the subtotal", () => {
          const cart = addItem(emptyCart(), "tote", 2);
          assert.deepEqual(totals(cart), { subtotal: 3800, tax: 722, total: 4522 });
        });
    """)
    write(repo, "src/views/cart-page.ts", """
        import type { Cart } from "../cart/cart.ts";
        import { totals } from "../cart/total.ts";
        import { formatMoney } from "../lib/money.ts";
        import { layout } from "./layout.ts";

        export function cartPage(cart: Cart): string {
          const { subtotal, tax, total } = totals(cart);
          const rows = cart.items
            .map(
              (item) =>
                `<tr><td>${item.name}</td><td>${item.quantity}</td>` +
                `<td class="amount">${formatMoney(item.price * item.quantity)}</td></tr>`,
            )
            .join("");
          return layout(
            "Your cart",
            `<table>
              ${rows}
              <tr><th colspan="2">Subtotal</th><td class="amount">${formatMoney(subtotal)}</td></tr>
              <tr><th colspan="2">VAT</th><td class="amount">${formatMoney(tax)}</td></tr>
              <tr><th colspan="2">Total</th><td class="amount">${formatMoney(total)}</td></tr>
            </table>
            <a href="/checkout">Go to checkout</a>`,
          );
        }
    """)
    write(repo, "src/server.ts", """
        import { createServer } from "node:http";
        import { addItem, emptyCart } from "./cart/cart.ts";
        import { products } from "./catalog/products.ts";
        import { cartPage } from "./views/cart-page.ts";
        import { layout } from "./views/layout.ts";

        const port = Number(process.env.PORT ?? 3001);

        // One cart for everybody, until there are sessions.
        const cart = addItem(addItem(emptyCart(), "tote", 2), "mug");

        const server = createServer((request, response) => {
          const started = performance.now();
          const { pathname } = new URL(request.url ?? "/", `http://${request.headers.host}`);
          let status = 200;
          let body = "";
          if (pathname === "/") {
            body = layout("Shop", products.map((product) => `<li>${product.name}</li>`).join(""));
          } else if (pathname === "/cart") {
            body = cartPage(cart);
          } else {
            status = 404;
            body = layout("Not found", "<p>There is nothing here.</p>");
          }
          response.writeHead(status, { "content-type": "text/html; charset=utf-8" });
          response.end(body);
          const took = Math.round(performance.now() - started);
          console.log(`${request.method} ${pathname} ${status} in ${took} ms`);
        });

        server.listen(port, () => console.log(`ready on http://localhost:${port}`));
    """)
    commit(repo, "Cart totals with VAT, and the cart page", "2026-11-06T11:05:00")

    write(repo, "src/cart/shipping.ts", """
        import type { Cents } from "../lib/money.ts";
        import type { Cart } from "./cart.ts";
        import { findProduct } from "../catalog/products.ts";

        const BASE_RATE: Cents = 490;
        /** Above this weight, a parcel costs more. */
        const HEAVY_FROM_GRAMS = 1000;
        const HEAVY_SURCHARGE: Cents = 300;

        export function weight(cart: Cart): number {
          return cart.items.reduce(
            (grams, item) => grams + (findProduct(item.productId)?.weightGrams ?? 0) * item.quantity,
            0,
          );
        }

        export function shipping(cart: Cart): Cents {
          if (cart.items.length === 0) return 0;
          return weight(cart) >= HEAVY_FROM_GRAMS ? BASE_RATE + HEAVY_SURCHARGE : BASE_RATE;
        }
    """)
    write(repo, "test/shipping.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { addItem, emptyCart } from "../src/cart/cart.ts";
        import { shipping } from "../src/cart/shipping.ts";

        test("an empty cart ships for nothing", () => {
          assert.equal(shipping(emptyCart()), 0);
        });

        test("a light parcel costs the base rate", () => {
          assert.equal(shipping(addItem(emptyCart(), "mug")), 490);
        });

        test("a heavy parcel costs more", () => {
          assert.equal(shipping(addItem(emptyCart(), "notebook", 4)), 790);
        });
    """)
    commit(repo, "Shipping by weight", "2026-11-11T16:48:00")

    write(repo, "src/checkout/legacy-coupons.ts", """
        import type { Cents } from "../lib/money.ts";

        // Coupons from the old shop: fixed amounts, typed in by support.
        // Kept until the last of them ran out in October.
        const coupons: Record<string, Cents> = {
          WELCOME5: 500,
          SORRY10: 1000,
        };

        export function couponValue(code: string): Cents {
          return coupons[code.trim().toUpperCase()] ?? 0;
        }
    """)
    write(repo, "src/checkout/checkout.ts", """
        import type { Cart } from "../cart/cart.ts";
        import { shipping } from "../cart/shipping.ts";
        import { totals } from "../cart/total.ts";
        import type { Cents } from "../lib/money.ts";
        import { couponValue } from "./legacy-coupons.ts";

        export interface Order {
          items: Cart["items"];
          shipping: Cents;
          total: Cents;
          email: string;
        }

        export function placeOrder(cart: Cart, email: string, coupon = ""): Order {
          if (cart.items.length === 0) throw new Error("The cart is empty");
          if (!email.includes("@")) throw new Error("An email address is needed");
          const delivery = shipping(cart);
          const total = Math.max(0, totals(cart).total + delivery - couponValue(coupon));
          return { items: cart.items, shipping: delivery, total, email };
        }
    """)
    write(repo, "src/checkout/payment.ts", """
        import type { Order } from "./checkout.ts";

        export interface Payment {
          orderTotal: number;
          reference: string;
          status: "pending" | "paid" | "failed";
        }

        let counter = 0;

        /** Starts a payment; the provider confirms it later by webhook. */
        export function startPayment(order: Order): Payment {
          counter += 1;
          const reference = `ord-${new Date().getFullYear()}-${String(counter).padStart(5, "0")}`;
          return { orderTotal: order.total, reference, status: "pending" };
        }
    """)
    write(repo, "src/views/checkout-page.ts", """
        import { formatMoney } from "../lib/money.ts";
        import type { Order } from "../checkout/checkout.ts";
        import { layout } from "./layout.ts";

        export function checkoutPage(order: Order): string {
          return layout(
            "Checkout",
            `<p>Shipping: ${formatMoney(order.shipping)}</p>
            <p><strong>To pay: ${formatMoney(order.total)}</strong></p>
            <form method="post" action="/checkout">
              <label>Email <input name="email" type="email" required></label>
              <button>Pay now</button>
            </form>`,
          );
        }
    """)
    write(repo, "test/checkout.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { addItem, emptyCart } from "../src/cart/cart.ts";
        import { placeOrder } from "../src/checkout/checkout.ts";

        test("an order adds shipping to the total", () => {
          const order = placeOrder(addItem(emptyCart(), "mug"), "kim@example.com");
          assert.equal(order.total, 1773 + 490);
        });

        test("an empty cart cannot be ordered", () => {
          assert.throws(() => placeOrder(emptyCart(), "kim@example.com"), /empty/);
        });
    """)
    commit(repo, "Checkout: place an order and start its payment", "2026-11-18T10:21:00")

    write(repo, "src/catalog/search.ts", """
        import { products, type Product } from "./products.ts";

        /** Products whose name has every word of the query. */
        export function search(query: string): Product[] {
          const words = query.toLowerCase().split(/\\s+/).filter(Boolean);
          if (words.length === 0) return products;
          return products.filter((product) =>
            words.every((word) => product.name.toLowerCase().includes(word)),
          );
        }
    """)
    write(repo, "test/search.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { search } from "../src/catalog/search.ts";

        test("every word has to match", () => {
          assert.deepEqual(search("canvas bag").map((product) => product.id), ["tote"]);
          assert.deepEqual(search("canvas mug"), []);
        });
    """)
    commit(repo, "Search the catalog by name", "2026-11-25T15:02:00")
    git(repo, "push", "-q", "-u", "origin", "main")
    database(repo)

    # Two branches beside the one worked on: a fix that is pushed, and a
    # feature whose last commit is not.
    git(repo, "switch", "-q", "-c", "fix/heavy-parcels")
    write(repo, "src/cart/shipping.ts", open(os.path.join(repo, "src/cart/shipping.ts")).read().replace(
        "weight(cart) >= HEAVY_FROM_GRAMS", "weight(cart) > HEAVY_FROM_GRAMS",
    ))
    commit(repo, "Shipping: the surcharge starts above 1 kg, not at it", "2026-11-27T11:32:00")
    git(repo, "push", "-q", "-u", "origin", "fix/heavy-parcels")

    git(repo, "switch", "-q", "-c", "feature/payment-webhook", "main")
    write(repo, "src/checkout/webhook.ts", """
        import type { Payment } from "./payment.ts";

        export interface PaymentEvent {
          reference: string;
          type: "payment.succeeded" | "payment.failed";
        }

        /** What the provider says of a payment, applied to it. */
        export function applyEvent(payment: Payment, event: PaymentEvent): Payment {
          if (payment.reference !== event.reference) return payment;
          return { ...payment, status: event.type === "payment.succeeded" ? "paid" : "failed" };
        }
    """)
    write(repo, "test/webhook.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { applyEvent } from "../src/checkout/webhook.ts";

        test("a payment that succeeded is paid", () => {
          const payment = { orderTotal: 2263, reference: "ord-2026-00041", status: "pending" as const };
          const event = { reference: "ord-2026-00041", type: "payment.succeeded" as const };
          assert.equal(applyEvent(payment, event).status, "paid");
        });
    """)
    commit(repo, "Payments are confirmed by the provider's webhook", "2026-11-30T14:05:00")
    git(repo, "push", "-q", "-u", "origin", "feature/payment-webhook")
    write(repo, "src/checkout/signature.ts", """
        import { createHmac, timingSafeEqual } from "node:crypto";

        /** Whether `signature` is the provider's for `body`. */
        export function signed(body: string, signature: string, secret: string): boolean {
          const expected = createHmac("sha256", secret).update(body).digest("hex");
          return (
            signature.length === expected.length &&
            timingSafeEqual(Buffer.from(signature), Buffer.from(expected))
          );
        }
    """)
    commit(repo, "Webhook: refuse a payload that is not signed", "2026-12-01T16:40:00")
    git(repo, "switch", "-q", "main")

    # The feature branch: two commits not pushed yet.
    git(repo, "switch", "-q", "-c", "feature/discount-codes")
    git(repo, "push", "-q", "-u", "origin", "feature/discount-codes")
    write(repo, "src/cart/discounts.ts", """
        import { percentOf, type Cents } from "../lib/money.ts";

        export interface Discount {
          code: string;
          /** Percent off the subtotal. */
          percent: number;
        }

        const discounts: Discount[] = [
          { code: "SAVE10", percent: 10 },
          { code: "FRIENDS20", percent: 20 },
        ];

        export function findDiscount(code: string): Discount | undefined {
          const wanted = code.trim().toUpperCase();
          return discounts.find((discount) => discount.code === wanted);
        }

        export function discountOn(amount: Cents, discount: Discount | undefined): Cents {
          return discount ? percentOf(amount, discount.percent) : 0;
        }
    """)
    commit(repo, "Discount codes: look one up, work out what it takes off", "2026-12-03T10:40:00")
    write(repo, "src/cart/cart.ts", open(os.path.join(repo, "src/cart/cart.ts")).read().replace(
        "export interface Cart {\n  items: CartItem[];\n}",
        "export interface Cart {\n  items: CartItem[];\n  /** A discount code the customer typed in. */\n  discountCode?: string;\n}",
    ))
    commit(repo, "Cart remembers its discount code", "2026-12-04T09:15:00")

    # Work in progress, not committed: the total takes the discount off,
    # the cart page shows it, the old coupons go, new tests and notes.
    write(repo, "src/lib/money.ts", """
        /** An amount of money in cents: never a fraction. */
        export type Cents = number;

        export function formatMoney(amount: Cents, currency = "EUR"): string {
          return new Intl.NumberFormat("en-IE", { style: "currency", currency }).format(amount / 100);
        }

        /** A share of an amount, e.g. a tax or a discount, to the nearest cent. */
        export function percentOf(amount: Cents, percent: number): Cents {
          return Math.round((amount * percent) / 100);
        }
    """)
    write(repo, "src/cart/total.ts", """
        import { percentOf, type Cents } from "../lib/money.ts";
        import type { Cart } from "./cart.ts";
        import { discountOn, findDiscount } from "./discounts.ts";

        /** VAT in percent. */
        export const TAX_RATE = 19;

        export interface Totals {
          subtotal: Cents;
          discount: Cents;
          tax: Cents;
          total: Cents;
        }

        export function subtotal(cart: Cart): Cents {
          return cart.items.reduce((sum, item) => sum + item.price * item.quantity, 0);
        }

        export function totals(cart: Cart): Totals {
          const gross = subtotal(cart);
          const discount = discountOn(gross, findDiscount(cart.discountCode ?? ""));
          // The discount comes off before tax: VAT is owed on what is paid.
          const net = gross - discount;
          const tax = percentOf(net, TAX_RATE);
          return { subtotal: gross, discount, tax, total: net + tax };
        }
    """)
    page = open(os.path.join(repo, "src/views/cart-page.ts")).read()
    page = page.replace("const { subtotal, tax, total } = totals(cart);", "const { subtotal, discount, tax, total } = totals(cart);")
    page = page.replace(
        '''      <tr><th colspan="2">VAT</th>''',
        '''      ${discount ? `<tr><th colspan="2">Discount ${cart.discountCode}</th><td class="amount">−${formatMoney(discount)}</td></tr>` : ""}
      <tr><th colspan="2">VAT</th>''',
    )
    with open(os.path.join(repo, "src/views/cart-page.ts"), "w") as file:
        file.write(page)
    checkout = open(os.path.join(repo, "src/checkout/checkout.ts")).read()
    checkout = checkout.replace('import { couponValue } from "./legacy-coupons.ts";\n', "")
    checkout = checkout.replace('export function placeOrder(cart: Cart, email: string, coupon = ""): Order {', "export function placeOrder(cart: Cart, email: string): Order {")
    checkout = checkout.replace("  const total = Math.max(0, totals(cart).total + delivery - couponValue(coupon));\n", "  const total = totals(cart).total + delivery;\n")
    with open(os.path.join(repo, "src/checkout/checkout.ts"), "w") as file:
        file.write(checkout)
    os.remove(os.path.join(repo, "src/checkout/legacy-coupons.ts"))
    write(repo, "test/total.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { addItem, emptyCart } from "../src/cart/cart.ts";
        import { totals } from "../src/cart/total.ts";

        test("an empty cart costs nothing", () => {
          assert.deepEqual(totals(emptyCart()), { subtotal: 0, discount: 0, tax: 0, total: 0 });
        });

        test("tax is added on top of the subtotal", () => {
          const cart = addItem(emptyCart(), "tote", 2);
          assert.deepEqual(totals(cart), { subtotal: 3800, discount: 0, tax: 722, total: 4522 });
        });
    """)
    write(repo, "test/discounts.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { addItem, emptyCart } from "../src/cart/cart.ts";
        import { findDiscount } from "../src/cart/discounts.ts";
        import { totals } from "../src/cart/total.ts";

        test("codes are found whatever their case", () => {
          assert.equal(findDiscount(" save10 ")?.percent, 10);
          assert.equal(findDiscount("nope"), undefined);
        });

        test("the discount comes off before tax", () => {
          const cart = { ...addItem(emptyCart(), "tote", 2), discountCode: "SAVE10" };
          assert.deepEqual(totals(cart), { subtotal: 3800, discount: 380, tax: 650, total: 4070 });
        });
    """)
    write(repo, "docs/discount-codes.md", """
        # Discount codes

        A code takes a percentage off the subtotal, before tax. One code per
        cart; the last one typed in wins.

        | Code      | Off  |
        |-----------|------|
        | SAVE10    | 10 % |
        | FRIENDS20 | 20 % |

        The fixed-amount coupons of the old shop are gone: the last of them
        ran out in October.
    """)


def database(repo):
    """The shop's database, a SQLite file, and the `.env` that names it:
    floon's Database tool reads `DATABASE_URL` (or `DB_URL`, or Laravel's
    `DB_*`) from the project's `.env`. Git ignores both."""
    write(repo, ".env", """
        PORT=3001
        DATABASE_URL=sqlite:data/shop.sqlite
    """)
    path = os.path.join(repo, "data", "shop.sqlite")
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if os.path.exists(path):
        os.remove(path)
    db = sqlite3.connect(path)
    db.executescript("""
        CREATE TABLE products (
          id INTEGER PRIMARY KEY,
          sku TEXT NOT NULL UNIQUE,
          name TEXT NOT NULL,
          price_cents INTEGER NOT NULL,
          stock INTEGER NOT NULL DEFAULT 0,
          added_on TEXT NOT NULL
        );
        CREATE TABLE customers (
          id INTEGER PRIMARY KEY,
          email TEXT NOT NULL UNIQUE,
          country TEXT NOT NULL
        );
        CREATE TABLE discount_codes (
          code TEXT PRIMARY KEY,
          percent INTEGER NOT NULL
        );
        CREATE TABLE orders (
          id INTEGER PRIMARY KEY,
          reference TEXT NOT NULL UNIQUE,
          customer_id INTEGER NOT NULL REFERENCES customers(id),
          status TEXT NOT NULL,
          shipping_cents INTEGER NOT NULL,
          total_cents INTEGER NOT NULL,
          placed_at TEXT NOT NULL
        );
        CREATE TABLE order_items (
          id INTEGER PRIMARY KEY,
          order_id INTEGER NOT NULL REFERENCES orders(id),
          product_id INTEGER NOT NULL REFERENCES products(id),
          quantity INTEGER NOT NULL,
          price_cents INTEGER NOT NULL
        );
        CREATE VIEW open_orders AS
          SELECT reference, status, total_cents, placed_at FROM orders WHERE status <> 'shipped';
    """)
    # Sku, name, price, how many are left, when it was added, and its
    # weight in grams, which only prices the shipping of the orders below.
    # Six short columns: the whole table shows in a tab beside the panels.
    products = [
        ("mug", "Enamel mug", 1490, 42, "2026-11-02", 180),
        ("tote", "Canvas tote bag", 1900, 17, "2026-11-02", 240),
        ("notebook", "Dotted notebook", 1250, 0, "2026-11-02", 310),
        ("poster", "Riso poster, A2", 2400, 8, "2026-11-02", 120),
        ("pencils", "Pencil set", 890, 64, "2026-11-09", 95),
        ("bottle", "Steel bottle", 2200, 23, "2026-11-09", 290),
        ("cap", "Corduroy cap", 2600, 12, "2026-11-16", 110),
        ("socks", "Wool socks", 1400, 31, "2026-11-16", 85),
        ("candle", "Soy candle", 1650, 9, "2026-11-23", 420),
        ("stickers", "Sticker sheet", 450, 120, "2026-11-23", 12),
        ("apron", "Linen apron", 3400, 5, "2026-12-01", 330),
        ("planner", "Weekly planner", 1800, 14, "2026-12-01", 280),
    ]
    db.executemany(
        "INSERT INTO products (sku, name, price_cents, stock, added_on) VALUES (?, ?, ?, ?, ?)",
        [product[:5] for product in products],
    )
    customers = [("kim", "DE"), ("noor", "NL"), ("lena", "AT"), ("sam", "IE"), ("ada", "DE"), ("jo", "DK")]
    db.executemany(
        "INSERT INTO customers (email, country) VALUES (?, ?)",
        [(name + "@example.com", country) for name, country in customers],
    )
    db.executemany("INSERT INTO discount_codes VALUES (?, ?)", [("SAVE10", 10), ("FRIENDS20", 20)])
    # Customer, status, when, and what was bought: product and quantity.
    orders = [
        (1, "shipped", "2026-12-08 09:14", [("mug", 1)]),
        (2, "shipped", "2026-12-09 17:40", [("tote", 2)]),
        (3, "shipped", "2026-12-11 12:03", [("poster", 1), ("stickers", 3)]),
        (4, "shipped", "2026-12-14 20:26", [("bottle", 1), ("socks", 2)]),
        (1, "paid", "2026-12-17 08:51", [("planner", 1), ("pencils", 1)]),
        (5, "paid", "2026-12-18 13:37", [("apron", 1)]),
        (2, "paid", "2026-12-19 10:12", [("candle", 2), ("mug", 2)]),
        (6, "paid", "2026-12-20 19:05", [("cap", 1), ("socks", 1)]),
        (3, "pending", "2026-12-21 21:48", [("planner", 2)]),
        (4, "pending", "2026-12-22 07:30", [("tote", 1), ("notebook", 1)]),
    ]
    by_sku = {sku: (number, price, weight) for number, (sku, _, price, _, _, weight) in enumerate(products, 1)}
    for number, (customer, status, placed_at, items) in enumerate(orders, 41):
        net = sum(by_sku[sku][1] * quantity for sku, quantity in items)
        grams = sum(by_sku[sku][2] * quantity for sku, quantity in items)
        shipping = 790 if grams > 1000 else 490
        total = net + round(net * 19 / 100) + shipping
        order = db.execute(
            "INSERT INTO orders (reference, customer_id, status, shipping_cents, total_cents, placed_at)"
            " VALUES (?, ?, ?, ?, ?, ?)",
            (f"ord-2026-{number:05d}", customer, status, shipping, total, placed_at),
        ).lastrowid
        db.executemany(
            "INSERT INTO order_items (order_id, product_id, quantity, price_cents) VALUES (?, ?, ?, ?)",
            [(order, by_sku[sku][0], quantity, by_sku[sku][1]) for sku, quantity in items],
        )
    db.commit()
    db.close()


def api():
    repo = start("api")
    if not repo:
        return
    write(repo, ".gitignore", "node_modules/\n.env\n.claude/\n*.log\n")
    write(repo, "package.json", """
        {
          "name": "api",
          "private": true,
          "type": "module",
          "scripts": {
            "dev": "node --watch --watch-preserve-output src/server.ts",
            "test": "node --test"
          }
        }
    """)
    write(repo, "README.md", """
        # api

        Orders and stock for the shop, as JSON over HTTP.

        ```sh
        npm run dev    # http://localhost:4000
        npm test
        ```
    """)
    write(repo, "src/server.ts", """
        import { createServer } from "node:http";
        import { health } from "./routes/health.ts";
        import { listOrders } from "./routes/orders.ts";
        import { stockOf } from "./routes/stock.ts";

        const port = Number(process.env.PORT ?? 4000);

        const server = createServer((request, response) => {
          const started = performance.now();
          const url = new URL(request.url ?? "/", `http://${request.headers.host}`);
          let status = 200;
          let body: unknown;
          if (url.pathname === "/health") body = health();
          else if (url.pathname === "/orders") body = listOrders();
          else if (url.pathname.startsWith("/stock/")) body = stockOf(url.pathname.slice(7));
          else {
            status = 404;
            body = { error: "not found" };
          }
          response.writeHead(status, { "content-type": "application/json" });
          response.end(JSON.stringify(body));
          const took = (performance.now() - started).toFixed(1);
          console.log(`${new Date().toISOString().slice(11, 19)} ${request.method} ${url.pathname} ${status} ${took}ms`);
        });

        server.listen(port, () => console.log(`api listening on http://localhost:${port}`));
    """)
    write(repo, "src/routes/health.ts", """
        const started = Date.now();

        export function health() {
          return { ok: true, uptimeSeconds: Math.round((Date.now() - started) / 1000) };
        }
    """)
    write(repo, "src/routes/orders.ts", """
        export interface Order {
          reference: string;
          email: string;
          totalCents: number;
          status: "pending" | "paid" | "shipped";
        }

        const orders: Order[] = [
          { reference: "ord-2026-00041", email: "kim@example.com", totalCents: 2263, status: "shipped" },
          { reference: "ord-2026-00042", email: "noor@example.com", totalCents: 4522, status: "paid" },
          { reference: "ord-2026-00043", email: "lena@example.com", totalCents: 1980, status: "pending" },
        ];

        export function listOrders(): Order[] {
          return orders;
        }

        export function findOrder(reference: string): Order | undefined {
          return orders.find((order) => order.reference === reference);
        }
    """)
    write(repo, "src/routes/stock.ts", """
        const stock: Record<string, number> = { mug: 42, tote: 17, notebook: 0, poster: 8 };

        export function stockOf(productId: string) {
          const left = stock[productId];
          if (left === undefined) return { error: "no such product" };
          return { productId, left, available: left > 0 };
        }
    """)
    write(repo, "src/middleware/auth.ts", """
        import type { IncomingMessage } from "node:http";

        /** The shop calls with a key of its own; nobody else may. */
        export function allowed(request: IncomingMessage, key = process.env.API_KEY): boolean {
          return Boolean(key) && request.headers.authorization === `Bearer ${key}`;
        }
    """)
    write(repo, "test/stock.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { stockOf } from "../src/routes/stock.ts";

        test("a product that ran out is not available", () => {
          assert.deepEqual(stockOf("notebook"), { productId: "notebook", left: 0, available: false });
        });

        test("an unknown product is an error", () => {
          assert.deepEqual(stockOf("unicorn"), { error: "no such product" });
        });
    """)
    write(repo, "test/orders.test.ts", """
        import assert from "node:assert/strict";
        import { test } from "node:test";
        import { findOrder, listOrders } from "../src/routes/orders.ts";

        test("orders are found by their reference", () => {
          assert.equal(findOrder("ord-2026-00042")?.status, "paid");
          assert.equal(findOrder("ord-0000-00000"), undefined);
          assert.equal(listOrders().length, 3);
        });
    """)
    commit(repo, "Orders, stock and a health check", "2026-11-09T13:20:00")
    write(repo, "docs/deploy.md", """
        # Deploying

        The API runs as one process behind the proxy. Set `PORT` and
        `API_KEY`, then start `node src/server.ts`.
    """)
    commit(repo, "How to deploy", "2026-11-20T17:10:00")
    git(repo, "push", "-q", "-u", "origin", "main")


def docs():
    repo = start("docs")
    if not repo:
        return
    write(repo, "index.md", """
        # Shop handbook

        How the shop works, for the people who run it.

        - [Getting started](guides/getting-started.md)
        - [Orders and refunds](guides/orders.md)
        - [Shipping rates](guides/shipping.md)
    """)
    write(repo, "guides/getting-started.md", """
        # Getting started

        You need Node 24. Clone `shop` and `api`, then in each:

        ```sh
        npm run dev
        ```

        The shop is at http://localhost:3001, the API at http://localhost:4000.
    """)
    write(repo, "guides/orders.md", """
        # Orders and refunds

        An order is `pending` until the payment provider confirms it, then
        `paid`, and `shipped` once the parcel has left.

        Refunds go back the way the money came, within 14 days.
    """)
    write(repo, "guides/shipping.md", """
        # Shipping rates

        | Parcel       | Rate   |
        |--------------|--------|
        | Up to 1 kg   | 4.90 € |
        | Above 1 kg   | 7.90 € |
    """)
    write(repo, "CHANGELOG.md", """
        # Changelog

        ## November 2026

        - Shipping by weight
        - Search in the catalog
    """)
    commit(repo, "The handbook", "2026-11-12T09:00:00")
    git(repo, "push", "-q", "-u", "origin", "main")


def dotfiles():
    repo = start("dotfiles")
    if not repo:
        return
    write(repo, "README.md", "# dotfiles\n\nShell, git and editor settings. `./link.sh` puts them in place.\n")
    write(repo, "bash/aliases", "alias g=git\nalias ll='ls -l'\nalias t='npm test'\n")
    write(repo, "git/config", "[pull]\n\trebase = true\n[alias]\n\tst = status --short\n\tlg = log --oneline --graph\n")
    write(repo, "link.sh", '#!/bin/sh\nln -sf "$PWD/bash/aliases" ~/.bash_aliases\nln -sf "$PWD/git/config" ~/.config/git/config\n')
    commit(repo, "Shell and git settings", "2026-09-30T20:15:00")
    git(repo, "push", "-q", "-u", "origin", "main")


def main():
    if "--database" in sys.argv:
        database(os.path.join(HOME, "shop"))
        return
    if "--fresh" in sys.argv:
        for name in ("shop", "api", "docs", "dotfiles"):
            shutil.rmtree(os.path.join(HOME, name), ignore_errors=True)
            shutil.rmtree(os.path.join(REMOTES, name + ".git"), ignore_errors=True)
    for build in (shop, api, docs, dotfiles):
        build()


main()
