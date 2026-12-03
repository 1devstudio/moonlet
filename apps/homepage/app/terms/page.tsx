import { legalRoute } from "@/components/LegalPageView";
import "../docs/docs.css";

// /terms (X125), from content/legal/terms.md.
const route = legalRoute("terms");
export const generateMetadata = route.generateMetadata;
export default route.Page;
