import Link from "next/link";
import { buttonVariants } from "@bpvpn/ui/components/button";

export default function NotFound() {
  return (
    <div className="container-page flex flex-col items-start pt-24">
      <h1 className="text-[28px] leading-9 font-semibold">페이지를 찾을 수 없습니다</h1>
      <p className="mt-3 text-sm text-muted-foreground">주소가 바뀌었거나 없는 페이지입니다.</p>
      <Link href="/" className={buttonVariants({ variant: "outline", className: "mt-6" })}>
        처음으로
      </Link>
    </div>
  );
}
