import { useEffect, useState } from "react";
import { bucketFor, type Bucket } from "../api/layouts";

function current(): Bucket {
  return bucketFor(window.innerWidth);
}

export function useViewportBucket(): Bucket {
  const [bucket, setBucket] = useState(current);
  useEffect(() => {
    const update = () => setBucket(current());
    window.addEventListener("resize", update);
    update();
    return () => window.removeEventListener("resize", update);
  }, []);
  return bucket;
}
