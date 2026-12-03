import { legalRoute } from "@/components/LegalPageView";
import "../docs/docs.css";

// /privacy (X125), from content/legal/privacy.md.
const route = legalRoute("privacy");
export const generateMetadata = route.generateMetadata;
export default route.Page;
