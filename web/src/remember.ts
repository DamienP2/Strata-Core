// Les onglets choisis, gardés par page et par utilisateur (dans ce navigateur) : on revient
// sur une page, on retrouve l'onglet qu'on y avait laissé.
import { useState } from 'react';
import { useApp } from './api';

function slot(key: string): string {
  const user = useApp.getState().auth?.user?.username ?? '';
  return `strata.tabs.${user}.${key}`;
}

/** L'onglet laissé sur `key`, sinon `fallback`. */
export function recall(key: string, fallback: string): string {
  try {
    return localStorage.getItem(slot(key)) ?? fallback;
  } catch {
    return fallback;
  }
}

/** Garde l'onglet choisi sur `key`. */
export function remember(key: string, value: string) {
  try {
    localStorage.setItem(slot(key), value);
  } catch {
    /* navigation privée : rien de gardé */
  }
}

/** Un onglet gardé : comme `useState`, mais retrouvé au retour sur la page. `allowed` : les
 *  valeurs possibles (une valeur gardée qui n'en est plus une revient à `fallback`). */
export function useRememberedTab<T extends string>(key: string, fallback: T, allowed?: readonly T[]): [T, (v: T) => void] {
  const [v, setV] = useState<T>(() => {
    const got = recall(key, fallback) as T;
    return allowed && !allowed.includes(got) ? fallback : got;
  });
  return [
    v,
    (x: T) => {
      remember(key, x);
      setV(x);
    },
  ];
}
