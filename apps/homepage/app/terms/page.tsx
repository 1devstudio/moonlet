import type { Metadata } from "next";
import { LegalPageView } from "@/components/LegalPageView";
import { allLegal } from "@/lib/content";
import { findLegal } from "@/lib/legal";
import "../docs/docs.css";

// /terms (X125), from content/legal/terms.md.
const page = () => findLegal(allLegal(), "terms")!;

export function generateMetadata(): Metadata {
  return { title: { absolute: `${page().title} · moonlet` }, description: page().description };
}

export default function Page() {
  return <LegalPageView page={page()} />;
}
