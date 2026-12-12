import { useEffect, useState } from "react";
import { BUCKET_MAX_WIDTH, bucketFor, type Bucket } from "../api/layouts";

export const SHORT_TOUCH = `(max-height: 500px) and (pointer: coarse) and (max-width: ${BUCKET_MAX_WIDTH.tablet}px)`;

export function viewportBucket(width: number, shortTouch: boolean): Bucket {
  return shortTouch ? "phone" : bucketFor(width);
}

function current(): Bucket {
  return viewportBucket(window.innerWidth, window.matchMedia?.(SHORT_TOUCH).matches ?? false);
}

export function useViewportBucket(): Bucket {
  const [bucket, setBucket] = useState(current);
  useEffect(() => {
    const update = () => setBucket(current());
    const touch = window.matchMedia?.(SHORT_TOUCH);
    window.addEventListener("resize", update);
    touch?.addEventListener("change", update);
    update();
    return () => {
      window.removeEventListener("resize", update);
      touch?.removeEventListener("change", update);
    };
  }, []);
  return bucket;
}
