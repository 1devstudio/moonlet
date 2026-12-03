import { legalRoute } from "@/components/LegalPageView";
import "../docs/docs.css";

// /support (X125), from content/legal/support.md.
const route = legalRoute("support");
export const generateMetadata = route.generateMetadata;
export default route.Page;
