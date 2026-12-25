import type { Route } from "$lib/route.svelte";

declare global {
  namespace App {
    interface PageState {
      route?: Route;
    }
  }
}

export {};
