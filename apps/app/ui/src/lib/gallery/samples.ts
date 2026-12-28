import type { CarouselSlide, SearchResultItem, TableColumn } from "@swarm/ui";

import { t } from "#lib/i18n/index.svelte.ts";

export interface IsoRow {
  readonly id: string;
  readonly distro: string;
  readonly release: string;
  readonly edition: string;
  readonly arch: string;
  readonly fileName: string;
  readonly sizeGb: number;
  readonly sizeLabel: string;
}

interface DistroSpec {
  readonly name: string;
  readonly releases: readonly string[];
  readonly baseSizeGb: number;
}

const EDITIONS = ["Desktop", "Server", "Live", "Minimal", "Netinstall"] as const;
const EDITION_FACTORS: Readonly<Record<(typeof EDITIONS)[number], number>> = {
  Desktop: 1,
  Server: 0.55,
  Live: 0.95,
  Minimal: 0.35,
  Netinstall: 0.08,
};
const ARCHES = [
  { name: "amd64", factor: 1 },
  { name: "arm64", factor: 0.92 },
] as const;

// 20 real distributions x 5 releases x 5 editions x 2 architectures = 1,000
// unique catalogue rows. Sizes are illustrative sample values.
const DISTROS: readonly DistroSpec[] = [
  {
    name: "Ubuntu",
    releases: ["24.10", "24.04.1 LTS", "24.04 LTS", "22.04.5 LTS", "20.04.6 LTS"],
    baseSizeGb: 5.8,
  },
  {
    name: "Kubuntu",
    releases: ["24.10", "24.04.1 LTS", "24.04 LTS", "22.04.5 LTS", "20.04.6 LTS"],
    baseSizeGb: 5.6,
  },
  {
    name: "Xubuntu",
    releases: ["24.10", "24.04.1 LTS", "24.04 LTS", "22.04.5 LTS", "20.04.6 LTS"],
    baseSizeGb: 3.0,
  },
  {
    name: "Lubuntu",
    releases: ["24.10", "24.04.1 LTS", "24.04 LTS", "22.04.5 LTS", "20.04.6 LTS"],
    baseSizeGb: 2.8,
  },
  {
    name: "Edubuntu",
    releases: ["24.10", "24.04.1 LTS", "24.04 LTS", "22.04.5 LTS", "20.04.6 LTS"],
    baseSizeGb: 5.9,
  },
  {
    name: "Fedora",
    releases: ["41", "40", "39", "38", "37"],
    baseSizeGb: 2.3,
  },
  {
    name: "Debian",
    releases: ["12.7", "12.6", "12.5", "12.4", "11.11"],
    baseSizeGb: 4.0,
  },
  {
    name: "Linux Mint",
    releases: ["22", "21.3", "21.2", "21.1", "20.3"],
    baseSizeGb: 2.9,
  },
  {
    name: "LMDE",
    releases: ["6", "5", "4", "3", "2"],
    baseSizeGb: 2.7,
  },
  {
    name: "Arch Linux",
    releases: ["2024.10.01", "2024.09.01", "2024.08.01", "2024.07.01", "2024.06.01"],
    baseSizeGb: 1.2,
  },
  {
    name: "Manjaro",
    releases: ["24.1", "24.0", "23.1", "23.0", "22.1"],
    baseSizeGb: 3.6,
  },
  {
    name: "openSUSE Leap",
    releases: ["15.6", "15.5", "15.4", "15.3", "15.2"],
    baseSizeGb: 4.7,
  },
  {
    name: "openSUSE Tumbleweed",
    releases: ["20241001", "20240901", "20240801", "20240701", "20240601"],
    baseSizeGb: 4.4,
  },
  {
    name: "Rocky Linux",
    releases: ["9.4", "9.3", "9.2", "8.10", "8.9"],
    baseSizeGb: 2.1,
  },
  {
    name: "AlmaLinux",
    releases: ["9.4", "9.3", "9.2", "8.10", "8.9"],
    baseSizeGb: 2.2,
  },
  {
    name: "Kali Linux",
    releases: ["2024.3", "2024.2", "2024.1", "2023.4", "2023.3"],
    baseSizeGb: 4.4,
  },
  {
    name: "Pop!_OS",
    releases: ["22.04 LTS", "22.04", "21.10", "21.04", "20.04 LTS"],
    baseSizeGb: 3.0,
  },
  {
    name: "elementary OS",
    releases: ["8.0", "7.1", "7.0", "6.1", "6.0"],
    baseSizeGb: 3.1,
  },
  {
    name: "Zorin OS",
    releases: ["17", "17 Lite", "16.3", "16.2", "16.1"],
    baseSizeGb: 3.3,
  },
  {
    name: "MX Linux",
    releases: ["23.4", "23.3", "23.2", "23.1", "21.3"],
    baseSizeGb: 2.0,
  },
];

function slug(value: string): string {
  return value
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
}

export function createIsoRows(): IsoRow[] {
  const rows: IsoRow[] = [];
  for (const distro of DISTROS) {
    for (const release of distro.releases) {
      for (const edition of EDITIONS) {
        for (const arch of ARCHES) {
          const sizeGb =
            Math.round(distro.baseSizeGb * EDITION_FACTORS[edition] * arch.factor * 10) / 10;
          rows.push({
            id: `iso-${String(rows.length + 1).padStart(4, "0")}`,
            distro: distro.name,
            release,
            edition,
            arch: arch.name,
            fileName: `${slug(distro.name)}-${slug(release)}-${slug(edition)}-${arch.name}.iso`,
            sizeGb,
            sizeLabel: `${sizeGb.toFixed(1)} GB`,
          });
        }
      }
    }
  }
  return rows;
}

export function createIsoColumns(): TableColumn<IsoRow>[] {
  return [
    {
      id: "distro",
      header: t("gallery.data.columnDistro"),
      cell: (row) => `${row.distro} ${row.release}`,
      sortable: true,
      sortValue: (row) => `${row.distro} ${row.release}`,
      width: "minmax(12rem, 1.5fr)",
    },
    {
      id: "edition",
      header: t("gallery.data.columnEdition"),
      cell: (row) => `${row.edition} · ${row.arch}`,
      sortable: true,
      sortValue: (row) => `${row.edition} ${row.arch}`,
      width: "minmax(8rem, 1fr)",
    },
    {
      id: "file",
      header: t("gallery.data.columnFile"),
      cell: (row) => row.fileName,
      sortable: true,
      sortValue: (row) => row.fileName,
      width: "minmax(16rem, 2fr)",
    },
    {
      id: "size",
      header: t("gallery.data.columnSize"),
      cell: (row) => row.sizeLabel,
      numeric: true,
      sortable: true,
      sortValue: (row) => row.sizeGb,
      width: "5.5rem",
    },
  ];
}

export function createSearchItems(): SearchResultItem[] {
  return [
    {
      id: "ubuntu-24.04.1",
      title: t("gallery.overlays.searchResultUbuntu"),
      supporting: t("gallery.overlays.searchSupportingUbuntu"),
      icon: "download",
    },
    {
      id: "debian-12.7",
      title: t("gallery.overlays.searchResultDebian"),
      supporting: t("gallery.overlays.searchSupportingDebian"),
      icon: "download",
    },
    {
      id: "big-buck-bunny",
      title: t("gallery.overlays.searchResultBunny"),
      supporting: t("gallery.overlays.searchSupportingBunny"),
      icon: "play_arrow",
    },
    {
      id: "sintel",
      title: t("gallery.overlays.searchResultSintel"),
      supporting: t("gallery.overlays.searchSupportingSintel"),
      icon: "play_arrow",
    },
    {
      id: "tears-of-steel",
      title: t("gallery.overlays.searchResultSteel"),
      supporting: t("gallery.overlays.searchSupportingSteel"),
      icon: "play_arrow",
    },
  ];
}

export function createMovieSlides(): CarouselSlide[] {
  return [
    {
      id: "big-buck-bunny",
      title: t("gallery.layout.movieBunnyTitle"),
      supporting: t("gallery.layout.movieBunnySupporting"),
      icon: "play_arrow",
      actionLabel: t("gallery.layout.carouselDetails"),
    },
    {
      id: "sintel",
      title: t("gallery.layout.movieSintelTitle"),
      supporting: t("gallery.layout.movieSintelSupporting"),
      icon: "play_arrow",
      actionLabel: t("gallery.layout.carouselDetails"),
    },
    {
      id: "tears-of-steel",
      title: t("gallery.layout.movieSteelTitle"),
      supporting: t("gallery.layout.movieSteelSupporting"),
      icon: "play_arrow",
      actionLabel: t("gallery.layout.carouselDetails"),
    },
    {
      id: "cosmos-laundromat",
      title: t("gallery.layout.movieCosmosTitle"),
      supporting: t("gallery.layout.movieCosmosSupporting"),
      icon: "play_arrow",
      actionLabel: t("gallery.layout.carouselDetails"),
    },
  ];
}
