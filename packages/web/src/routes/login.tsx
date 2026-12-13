import LoginForm from '@/features/auth/components/LoginForm';
import { pageTitle, type RouteHandle } from '@/lib/route-title';

export const handle: RouteHandle = pageTitle('auth.loginTitle');

export default function LoginPage() {
  return (
    <div className="flex flex-1 items-center justify-center px-4">
      <LoginForm />
    </div>
  );
}
